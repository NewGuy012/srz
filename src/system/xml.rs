use crate::system::text_util::{decode_html_entities, find_subslice_ignore_case};
use std::borrow::Cow;

fn scan_tag_close(bytes: &[u8], start: usize) -> (Option<usize>, bool) {
    let mut i = start;
    let mut quote = 0u8;
    let mut saw_gt = false;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == b'>' {
                saw_gt = true;
            }
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' || b == b'<' {
            return ((b == b'>').then_some(i), false);
        }
        i += 1;
    }
    (None, !saw_gt)
}

pub(crate) fn xml_local_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

pub(crate) fn xml_attr<'a>(attrs: &'a str, target_local: &str) -> Option<Cow<'a, str>> {
    let bytes = attrs.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        while i < len && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= len {
            break;
        }

        let name_start = i;
        while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        let attr_name = &attrs[name_start..i];
        if attr_name.is_empty() {
            i += 1;
            continue;
        }

        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }

        let val_slice = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            let val_start = i;
            while i < len && bytes[i] != quote {
                i += 1;
            }
            let slice = &attrs[val_start..i];
            if i < len && bytes[i] == quote {
                i += 1;
            }
            slice
        } else {
            let val_start = i;
            while i < len && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            &attrs[val_start..i]
        };

        if xml_local_name(attr_name).eq_ignore_ascii_case(target_local) {
            return Some(decode_html_entities(val_slice));
        }
    }

    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum XmlEvent<'a> {
    Start {
        name: &'a str,
        attrs: &'a str,
        is_empty: bool,
    },
    End {
        name: &'a str,
    },
    Text(&'a str),
    CData(&'a str),
}

const BOILERPLATE_TAGS: [(&str, &[u8]); 5] = [
    ("script", b"</script"),
    ("style", b"</style"),
    ("svg", b"</svg"),
    ("noscript", b"</noscript"),
    ("head", b"</head"),
];

/// Lightweight streaming XML/HTML token scanner.
pub(crate) struct XmlScanner<'a> {
    src: &'a str,
    pos: usize,
    skip_mask: u8,
    unclosed_mask: u8,
}

impl<'a> XmlScanner<'a> {
    pub(crate) fn new(src: &'a str) -> Self {
        Self {
            src,
            pos: 0,
            skip_mask: 0,
            unclosed_mask: 0,
        }
    }

    pub(crate) fn skip_boilerplate(mut self, skip_head: bool) -> Self {
        self.skip_mask = if skip_head { 0b1_1111 } else { 0b0_1111 };
        self
    }

    fn boilerplate_idx(&self, name: &str) -> Option<usize> {
        if self.skip_mask == 0 {
            return None;
        }
        let count = if (self.skip_mask & 0b1_0000) != 0 {
            5
        } else {
            4
        };
        BOILERPLATE_TAGS[..count]
            .iter()
            .position(|(tag, _)| name.eq_ignore_ascii_case(tag))
    }

    pub(crate) fn next_event(&mut self) -> Option<XmlEvent<'a>> {
        while self.pos < self.src.len() {
            let rest = &self.src[self.pos..];
            if !rest.starts_with('<') {
                let end = rest.find('<').unwrap_or(rest.len());
                self.pos += end;
                return Some(XmlEvent::Text(&rest[..end]));
            }

            if let Some(after) = rest.strip_prefix("<!--") {
                self.pos += after.find("-->").map(|p| 4 + p + 3).unwrap_or(rest.len());
                continue;
            }

            if let Some(after) = rest.strip_prefix("<![CDATA[") {
                if let Some(end) = after.find("]]>") {
                    self.pos += 9 + end + 3;
                    return Some(XmlEvent::CData(&after[..end]));
                }
                self.pos = self.src.len();
                return Some(XmlEvent::CData(after));
            }

            if let Some(after) = rest.strip_prefix("<?") {
                self.pos += after.find("?>").map(|p| 2 + p + 2).unwrap_or(rest.len());
                continue;
            }

            if rest.starts_with("<!") {
                let bytes = rest.as_bytes();
                let mut i = 2;
                let mut quote = 0u8;
                let mut bracket_depth = 0usize;
                while i < bytes.len() {
                    let b = bytes[i];
                    if quote != 0 {
                        if b == quote {
                            quote = 0;
                        }
                    } else if b == b'"' || b == b'\'' {
                        quote = b;
                    } else if b == b'[' {
                        bracket_depth += 1;
                    } else if b == b']' && bracket_depth > 0 {
                        bracket_depth -= 1;
                    } else if b == b'>' && bracket_depth == 0 {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                self.pos += i;
                continue;
            }

            if let Some(after) = rest.strip_prefix("</") {
                if let Some(end) = after.find('>') {
                    let name = after[..end].trim();
                    self.pos += 2 + end + 1;
                    if self.boilerplate_idx(name).is_some() {
                        continue;
                    }
                    return Some(XmlEvent::End { name });
                }
                self.pos = self.src.len();
                return Some(XmlEvent::Text(rest));
            }

            let valid_tag_start = rest
                .as_bytes()
                .get(1)
                .is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_' || b == b':');
            if !valid_tag_start {
                self.pos += 1;
                return Some(XmlEvent::Text("<"));
            }

            let (gt_pos, eof_without_gt) = scan_tag_close(rest.as_bytes(), 1);
            let Some(i) = gt_pos else {
                if eof_without_gt {
                    self.pos = self.src.len();
                    return Some(XmlEvent::Text(rest));
                }
                self.pos += 1;
                return Some(XmlEvent::Text("<"));
            };

            self.pos += i + 1;
            let raw_inner = rest[1..i].trim();
            let is_empty = raw_inner.strip_suffix('/').is_some_and(|before| {
                let last_tok = before
                    .rfind(|c: char| c.is_ascii_whitespace())
                    .map_or(before, |p| &before[p + 1..]);
                before.ends_with(|c: char| c.is_ascii_whitespace() || matches!(c, '"' | '\''))
                    || !last_tok.contains('=')
            });
            let inner = if is_empty {
                raw_inner[..raw_inner.len() - 1].trim_end()
            } else {
                raw_inner
            };
            if inner.is_empty() {
                continue;
            }

            let (name, attrs) = match inner.find(|c: char| c.is_ascii_whitespace()) {
                Some(ws) => (&inner[..ws], inner[ws..].trim_start()),
                None => (inner, ""),
            };
            if let Some(idx) = self.boilerplate_idx(name) {
                let bit = 1u8 << idx;
                if !is_empty && (self.unclosed_mask & bit) == 0 {
                    let close_prefix = BOILERPLATE_TAGS[idx].1;
                    let bytes = self.src.as_bytes();
                    let mut off = self.pos;
                    let mut closed = false;
                    while let Some(rel) = find_subslice_ignore_case(&bytes[off..], close_prefix) {
                        let mut j = off + rel + close_prefix.len();
                        while bytes.get(j).is_some_and(|b| b.is_ascii_whitespace()) {
                            j += 1;
                        }
                        if bytes.get(j) == Some(&b'>') {
                            self.pos = j + 1;
                            closed = true;
                            break;
                        }
                        off += rel + close_prefix.len();
                    }
                    if !closed {
                        self.unclosed_mask |= bit;
                    }
                }
                continue;
            }
            return Some(XmlEvent::Start {
                name,
                attrs,
                is_empty,
            });
        }
        None
    }

    /// Reads and entity-decodes text (preserving CDATA sections verbatim) inside `tag_name` until `</tag_name>`.
    pub(crate) fn read_text(&mut self, tag_name: &str) -> String {
        let mut out = String::new();
        let mut depth = 1usize;
        while let Some(ev) = self.next_event() {
            match ev {
                XmlEvent::Start {
                    name,
                    is_empty: false,
                    ..
                } if name.eq_ignore_ascii_case(tag_name) => {
                    depth += 1;
                }
                XmlEvent::End { name } if name.eq_ignore_ascii_case(tag_name) => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                XmlEvent::Text(t) => out.push_str(&decode_html_entities(t)),
                XmlEvent::CData(c) => out.push_str(c),
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_xml_scanner_and_attrs() {
        let xml = r#"<?xml version="1.0"?><!-- comment --><root xmlns:dc="http://purl.org"><dc:title>A &amp; B</dc:title><item id='i1' label="x > y"/><a href=https://x.com/>link</a></root>"#;
        let mut scanner = XmlScanner::new(xml);

        assert_eq!(
            scanner.next_event(),
            Some(XmlEvent::Start {
                name: "root",
                attrs: r#"xmlns:dc="http://purl.org""#,
                is_empty: false,
            })
        );
        assert!(matches!(
            scanner.next_event(),
            Some(XmlEvent::Start {
                name: "dc:title",
                ..
            })
        ));
        assert_eq!(scanner.read_text("dc:title"), "A & B");

        let Some(XmlEvent::Start {
            name,
            attrs,
            is_empty,
        }) = scanner.next_event()
        else {
            panic!("expected <item/>");
        };
        assert_eq!(name, "item");
        assert!(is_empty);
        assert_eq!(xml_attr(attrs, "id").as_deref(), Some("i1"));
        assert_eq!(xml_attr(attrs, "label").as_deref(), Some("x > y"));
        assert_eq!(xml_attr(attrs, "missing"), None);

        let Some(XmlEvent::Start {
            name,
            attrs,
            is_empty,
        }) = scanner.next_event()
        else {
            panic!("expected <a>");
        };
        assert_eq!((name, is_empty), ("a", false));
        assert_eq!(xml_attr(attrs, "href").as_deref(), Some("https://x.com/"));

        let mut pathological = "<a ".repeat(20_000);
        pathological.push_str(&"</".repeat(20_000));
        let mut pathological_scanner = XmlScanner::new(&pathological);
        while pathological_scanner.next_event().is_some() {}
    }
}
