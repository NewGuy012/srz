use crate::fs_util::read_file_bytes_limited;
use crate::render;
use crate::scraper::{ScrapedPage, WebScraper, bytes_to_lossy_utf8, clean_text, html_to_markdown};
use crate::system::text_util::{
    ends_with_ascii_case_insensitive, find_ascii_case_insensitive, url_decode,
};
use crate::system::xml::{XmlEvent, XmlScanner, xml_attr, xml_local_name};
use crate::system::zip::ZipReader;
use anyhow::{Context, Result};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Encoding, Object, ObjectId, Stream};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_PDF_TEXT_BYTES: usize = 50 * 1024 * 1024;
const MAX_EPUB_XML_BYTES: usize = 5 * 1024 * 1024;
const MAX_EPUB_CHAPTER_BYTES: usize = 15 * 1024 * 1024;
const MAX_EPUB_CHAPTER_COUNT: usize = 2000;
const MAX_OFFICE_XML_BYTES: usize = 25 * 1024 * 1024;
const MAX_ARCHIVE_TOTAL_BYTES: usize = 50 * 1024 * 1024;
const MAX_PPTX_SLIDES: usize = 1000;

struct LimitedSink {
    bytes: u64,
    max_bytes: u64,
    buf: Option<Vec<u8>>,
}

impl std::io::Write for LimitedSink {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.bytes = self.bytes.saturating_add(data.len() as u64);
        if self.bytes > self.max_bytes {
            return Err(std::io::Error::other("PDF size limit exceeded"));
        }
        if let Some(buf) = &mut self.buf {
            buf.extend_from_slice(data);
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn subdict<'a>(doc: &'a Document, d: Option<&'a Dictionary>, key: &[u8]) -> Option<&'a Dictionary> {
    doc.dereference(d?.get(key).ok()?).ok()?.1.as_dict().ok()
}

struct PdfWalker<'a> {
    doc: &'a Document,
    stream_budget: u64,
    max_text_bytes: usize,
    out: String,
    fonts: Vec<HashMap<Vec<u8>, Encoding<'a>>>,
    checked_tu: HashSet<ObjectId>,
    visited_xobjs: HashSet<ObjectId>,
}

impl<'a> PdfWalker<'a> {
    fn collect_fonts(
        &mut self,
        res: Option<&'a Dictionary>,
    ) -> Result<HashMap<Vec<u8>, Encoding<'a>>> {
        let mut map = HashMap::new();
        let Some(fonts) = subdict(self.doc, res, b"Font") else {
            return Ok(map);
        };
        for (name, val) in fonts.iter() {
            let Ok(fd) = self.doc.dereference(val).and_then(|(_, o)| o.as_dict()) else {
                continue;
            };
            if let Ok(tu) = fd.get(b"ToUnicode")
                && let Ok((mid, o)) = self.doc.dereference(tu)
                && let Ok(s) = o.as_stream()
                && mid.is_none_or(|id| self.checked_tu.insert(id))
            {
                PdfExtractor::stream_bytes(s, &mut self.stream_budget, false)?;
            }
            let enc = fd
                .get_font_encoding(self.doc)
                .unwrap_or(Encoding::SimpleEncoding(b"WinAnsiEncoding"));
            map.insert(name.clone(), enc);
        }
        Ok(map)
    }

    fn push_sep(&mut self, sep: char) {
        if !self.out.is_empty()
            && !self.out.ends_with('\n')
            && (sep == '\n' || !self.out.ends_with(' '))
        {
            self.out.push(sep);
        }
    }

    fn decode_operands(
        &mut self,
        font: (usize, &[u8]),
        ops: &[Object],
        depth: usize,
    ) -> Result<()> {
        anyhow::ensure!(
            depth <= 8,
            "PDF text operand array nesting exceeded depth limit"
        );
        for op in ops {
            match op {
                Object::String(bytes, _) => {
                    let start = self.out.len();
                    if self.fonts[font.0][font.1]
                        .write_to_string(bytes, &mut self.out)
                        .is_err()
                    {
                        self.out.truncate(start);
                        let _ = Encoding::SimpleEncoding(b"WinAnsiEncoding")
                            .write_to_string(bytes, &mut self.out);
                    }
                }
                Object::Array(arr) => self.decode_operands(font, arr, depth + 1)?,
                Object::Integer(i) if *i < -100 => self.push_sep(' '),
                Object::Real(f) if *f < -100.0 => self.push_sep(' '),
                _ => {}
            }
            anyhow::ensure!(
                self.out.len() <= self.max_text_bytes,
                "Extracted PDF text exceeds maximum allowed size of {} bytes",
                self.max_text_bytes
            );
        }
        Ok(())
    }

    fn walk_stream(
        &mut self,
        bytes: &[u8],
        res: Option<&'a Dictionary>,
        depth: usize,
    ) -> Result<()> {
        anyhow::ensure!(depth <= 16, "PDF XObject nesting exceeded depth limit");
        let content =
            Content::decode_strict(bytes).context("Failed to decode PDF content stream")?;
        let own = self.collect_fonts(res)?;
        let pushed = !own.is_empty();
        if pushed {
            self.fonts.push(own);
        }
        let r = self.walk_ops(&content.operations, res, depth);
        if pushed {
            self.fonts.pop();
        }
        r
    }

    fn walk_ops(
        &mut self,
        ops: &[Operation],
        res: Option<&'a Dictionary>,
        depth: usize,
    ) -> Result<()> {
        let (mut cur_font, mut last_tm_y): (Option<(usize, Vec<u8>)>, Option<f64>) = (None, None);
        for op in ops {
            let num = |i| match op.operands.get(i)? {
                Object::Integer(v) => Some(*v as f64),
                Object::Real(f) => Some(*f),
                _ => None,
            };
            let name0 = || op.operands.first().and_then(|o| o.as_name().ok());
            match op.operator.as_str() {
                "Tf" => {
                    cur_font = name0().and_then(|n| {
                        self.fonts
                            .iter()
                            .rposition(|m| m.contains_key(n))
                            .map(|i| (i, n.to_vec()))
                    });
                }
                "Tj" | "TJ" | "'" | "\"" => {
                    if op.operator == "'" || op.operator == "\"" {
                        self.push_sep('\n');
                    }
                    if let Some((idx, ref name)) = cur_font {
                        let name = name.clone();
                        let s = if op.operator == "\"" {
                            op.operands.get(2..).unwrap_or(&[])
                        } else {
                            &op.operands
                        };
                        self.decode_operands((idx, &name), s, 0)?;
                    }
                }
                "T*" | "ET" => self.push_sep('\n'),
                "Td" | "TD" => {
                    if let (Some(tx), Some(ty)) = (num(0), num(1)) {
                        if ty.abs() > 0.1 {
                            self.push_sep('\n');
                        } else if tx.abs() > 0.1 {
                            self.push_sep(' ');
                        }
                    }
                }
                "Tm" => {
                    if let Some(y) = num(5) {
                        self.push_sep(if last_tm_y.is_some_and(|p| (y - p).abs() > 0.5) {
                            '\n'
                        } else {
                            ' '
                        });
                        last_tm_y = Some(y);
                    }
                }
                "Do" => {
                    if let Some(entry) =
                        name0().and_then(|n| subdict(self.doc, res, b"XObject")?.get(n).ok())
                        && let Ok((mid, obj)) = self.doc.dereference(entry)
                        && let Ok(xobj) = obj.as_stream()
                        && xobj
                            .dict
                            .get(b"Subtype")
                            .and_then(Object::as_name)
                            .is_ok_and(|n| n == b"Form")
                        && mid.is_none_or(|id| self.visited_xobjs.insert(id))
                    {
                        let sub = PdfExtractor::stream_bytes(xobj, &mut self.stream_budget, true)?;
                        let sub_res = subdict(self.doc, Some(&xobj.dict), b"Resources").or(res);
                        let r = self.walk_stream(&sub, sub_res, depth + 1);
                        if let Some(id) = mid {
                            self.visited_xobjs.remove(&id);
                        }
                        r?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn finalize_document_page(
    path: Option<&Path>,
    default_filename: &str,
    default_title: &str,
    explicit_title: Option<String>,
    raw_text: &str,
    empty_msg: &str,
) -> Result<ScrapedPage> {
    let (content, word_count) = clean_text(raw_text);
    anyhow::ensure!(
        word_count >= 5,
        "{empty_msg} ({})",
        path.map(|p| p.display().to_string())
            .unwrap_or_else(|| "provided document".into())
    );
    let title = explicit_title
        .filter(|t| !t.trim().is_empty())
        .or_else(|| {
            path.and_then(|p| p.file_stem())
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| default_title.into());
    let url = path.map_or_else(
        || format!("file://{default_filename}"),
        |p| format!("file://{}", p.display()),
    );
    Ok(ScrapedPage {
        url,
        title: Some(title),
        content,
        word_count,
    })
}

fn is_epub_archive(archive: &ZipReader<'_>) -> bool {
    archive
        .read_file("mimetype", 128)
        .is_ok_and(|mt| mt.trim_ascii() == b"application/epub+zip")
        || archive.file_names().any(|n| n == "META-INF/container.xml")
}

fn is_docx_archive(archive: &ZipReader<'_>) -> bool {
    archive.file_names().any(|n| n == "word/document.xml")
}

fn parse_pptx_slide_number(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("ppt/slides/slide")?;
    if !ends_with_ascii_case_insensitive(rest, ".xml") {
        return None;
    }
    let num_str = &rest[..rest.len() - 4];
    if num_str.is_empty() || !num_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    num_str.parse::<u32>().ok()
}

fn is_pptx_archive(archive: &ZipReader<'_>) -> bool {
    archive
        .file_names()
        .any(|n| parse_pptx_slide_number(n).is_some())
}

#[derive(Copy, Clone)]
enum ZipDocKind {
    Docx,
    Pptx,
    Epub,
}

impl ZipDocKind {
    fn label(self) -> &'static str {
        match self {
            Self::Docx => "DOCX",
            Self::Pptx => "PPTX",
            Self::Epub => "EPUB",
        }
    }

    fn detect(archive: &ZipReader<'_>) -> Option<Self> {
        if is_docx_archive(archive) {
            Some(Self::Docx)
        } else if is_pptx_archive(archive) {
            Some(Self::Pptx)
        } else if is_epub_archive(archive) {
            Some(Self::Epub)
        } else {
            None
        }
    }

    fn extract(self, archive: &ZipReader<'_>, path: Option<&Path>) -> Result<ScrapedPage> {
        match self {
            Self::Docx => DocxExtractor::extract_from_archive(archive, path),
            Self::Pptx => PptxExtractor::extract_from_archive(archive, path),
            Self::Epub => EpubExtractor::extract_from_archive(archive, path),
        }
    }
}

pub struct DocumentLoader;

impl DocumentLoader {
    /// Validates and loads a local document (PDF, EPUB, DOCX, PPTX, HTML, Markdown, or plain text).
    pub fn load_file(path: &Path, scraper: &WebScraper) -> Result<ScrapedPage> {
        let fallback = || {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Local File".into())
        };
        let bytes = read_file_bytes_limited(path, MAX_FILE_BYTES, false, "Document")?;
        let is_ext = |ext| {
            path.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        };
        let ext_kind = if is_ext("docx") {
            Some(ZipDocKind::Docx)
        } else if is_ext("pptx") {
            Some(ZipDocKind::Pptx)
        } else if is_ext("epub") {
            Some(ZipDocKind::Epub)
        } else {
            None
        };
        let is_pdf = is_ext("pdf")
            || (ext_kind.is_none()
                && bytes[..bytes.len().min(1024)]
                    .windows(5)
                    .any(|w| w == b"%PDF-"));
        if is_pdf {
            return PdfExtractor::extract_from_bytes(&bytes, Some(path));
        }

        if let Some(kind) = ext_kind {
            let archive = ZipReader::with_max_total_bytes(&bytes, MAX_ARCHIVE_TOTAL_BYTES)
                .with_context(|| format!("Failed to open {} as zip archive", kind.label()))?;
            return kind.extract(&archive, Some(path));
        }

        if bytes.starts_with(b"PK\x03\x04")
            && let Ok(archive) = ZipReader::with_max_total_bytes(&bytes, MAX_ARCHIVE_TOTAL_BYTES)
            && let Some(kind) = ZipDocKind::detect(&archive)
        {
            return kind.extract(&archive, Some(path));
        }

        let raw = bytes_to_lossy_utf8(bytes);
        let (content, word_count, title) =
            Self::normalize_or_plain_text(scraper, &path.display().to_string(), raw, fallback);
        anyhow::ensure!(!content.trim().is_empty(), "File {:?} is empty.", path);
        Ok(ScrapedPage {
            url: format!("file://{}", path.display()),
            title: Some(title),
            content,
            word_count,
        })
    }

    /// Extracts clean text, word count, and title from raw string content, normalizing HTML if detected.
    pub fn normalize_or_plain_text(
        scraper: &WebScraper,
        source: &str,
        raw: String,
        fallback_title: impl FnOnce() -> String,
    ) -> (String, usize, String) {
        let path = Path::new(source);
        let is_md = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"));
        let trimmed = raw[..raw.floor_char_boundary(raw.len().min(2048))].trim_start();
        let looks_html = render::is_html_path(path)
            || (!is_md
                && ["<!doctype", "<html", "<body"]
                    .iter()
                    .any(|t| find_ascii_case_insensitive(trimmed, t).is_some()));
        if looks_html && let Ok(norm) = scraper.normalize(source, &raw) {
            return (
                norm.content,
                norm.word_count,
                norm.title.unwrap_or_else(fallback_title),
            );
        }
        let words = raw.split_whitespace().count();
        (raw, words, fallback_title())
    }
}

std::thread_local! {
    static OBJSTM_REMAINING: std::cell::Cell<u64> =
        const { std::cell::Cell::new(MAX_PDF_TEXT_BYTES as u64) };
}

#[derive(Default)]
struct PdfDictFlags {
    is_xref: bool,
    has_lzw: bool,
    chained_filters: bool,
    has_encrypt: bool,
}

pub struct PdfExtractor;

impl PdfExtractor {
    fn decode_flate_bounded(data: &[u8], max_bytes: u64, capture: bool) -> Result<(u64, Vec<u8>)> {
        use std::io::Read;
        let mut sink = LimitedSink {
            bytes: 0,
            max_bytes,
            buf: capture.then(Vec::new),
        };
        let cap = max_bytes.saturating_add(1);
        let mut res = std::io::copy(
            &mut flate2::read::ZlibDecoder::new(data).take(cap),
            &mut sink,
        );
        if res.is_err() && sink.bytes == 0 && data.len() > 2 {
            res = std::io::copy(
                &mut flate2::read::DeflateDecoder::new(&data[2..]).take(cap),
                &mut sink,
            );
        }
        anyhow::ensure!(
            sink.bytes <= max_bytes,
            "Decompressed PDF stream data exceeds maximum allowed size of {MAX_PDF_TEXT_BYTES} bytes"
        );
        anyhow::ensure!(
            !(capture && !data.is_empty() && sink.bytes == 0 && res.is_err()),
            "Failed to decompress FlateDecode PDF stream"
        );
        Ok((sink.bytes, sink.buf.unwrap_or_default()))
    }

    fn eq_pdf_name(mut raw: &[u8], target: &[u8]) -> bool {
        let hex = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        };
        target.iter().all(|&t| {
            let b = match raw {
                [b'#', a, c, r @ ..] if hex(*a).and(hex(*c)).is_some() => {
                    raw = r;
                    (hex(*a).unwrap_or(0) << 4) | hex(*c).unwrap_or(0)
                }
                [x, r @ ..] => {
                    raw = r;
                    *x
                }
                [] => return false,
            };
            b == t
        }) && raw.is_empty()
    }

    fn scan_pdf_dict_flags(dict: &[u8]) -> PdfDictFlags {
        let mut flags = PdfDictFlags::default();
        let (mut k, mut depth, mut after_filter, mut in_arr, mut arr_count) =
            (0, 0usize, false, false, 0usize);
        while k < dict.len() {
            match dict[k] {
                b'<' if dict.get(k + 1) == Some(&b'<') => {
                    depth += 1;
                    after_filter = false;
                    k += 2;
                }
                b'>' if dict.get(k + 1) == Some(&b'>') => {
                    depth = depth.saturating_sub(1);
                    after_filter = false;
                    k += 2;
                }
                b'(' => {
                    let mut p = 1usize;
                    while k + 1 < dict.len() && p > 0 {
                        k += 1;
                        match dict[k] {
                            b'\\' => k += 1,
                            b'(' => p += 1,
                            b')' => p -= 1,
                            _ => {}
                        }
                    }
                    k += 1;
                }
                b'%' => {
                    while k < dict.len() && !matches!(dict[k], b'\r' | b'\n') {
                        k += 1;
                    }
                }
                b'[' if after_filter => {
                    (in_arr, after_filter, arr_count, k) = (true, false, 0, k + 1)
                }
                b']' if in_arr => {
                    flags.chained_filters |= arr_count > 1;
                    (in_arr, k) = (false, k + 1);
                }
                b'/' => {
                    let s = k + 1;
                    k = s;
                    while k < dict.len() && !b"()<>[]{}/% \t\r\n\0\x0c".contains(&dict[k]) {
                        k += 1;
                    }
                    let tok = &dict[s..k];
                    if depth <= 1 {
                        flags.is_xref |= Self::eq_pdf_name(tok, b"XRef");
                        flags.has_encrypt |= Self::eq_pdf_name(tok, b"Encrypt");
                    }
                    flags.has_lzw |= Self::eq_pdf_name(tok, b"LZWDecode");
                    if in_arr {
                        arr_count += 1;
                    } else {
                        after_filter = Self::eq_pdf_name(tok, b"Filter");
                    }
                }
                b => {
                    after_filter &= b" \t\r\n\0\x0c".contains(&b);
                    k += 1;
                }
            }
        }
        flags.chained_filters |= in_arr && arr_count > 1;
        flags
    }

    fn find_following_dict(bytes: &[u8], mut start: usize) -> Option<&[u8]> {
        loop {
            while start < bytes.len() && b" \t\r\n\0\x0c".contains(&bytes[start]) {
                start += 1;
            }
            if bytes.get(start) == Some(&b'%') {
                while start < bytes.len() && !matches!(bytes[start], b'\r' | b'\n') {
                    start += 1;
                }
            } else {
                break;
            }
        }
        if !bytes[start..].starts_with(b"<<") {
            return None;
        }
        let max_end = bytes.len().min(start.saturating_add(64 * 1024));
        let (mut i, mut depth) = (start + 2, 1usize);
        while i + 1 < max_end && depth > 0 {
            if bytes[i] == b'(' {
                let mut p = 1usize;
                while i + 1 < max_end && p > 0 {
                    i += 1;
                    match bytes[i] {
                        b'\\' => i += 1,
                        b'(' => p += 1,
                        b')' => p -= 1,
                        _ => {}
                    }
                }
                i += 1;
            } else if bytes[i..i + 2] == *b"<<" {
                depth += 1;
                i += 2;
            } else if bytes[i..i + 2] == *b">>" {
                depth -= 1;
                i += 2;
            } else {
                i += 1;
            }
        }
        (depth == 0).then(|| &bytes[start..i])
    }

    fn inspect_preceding_xref_dict(bytes: &[u8], kw_pos: usize) -> Result<bool> {
        let mut end = kw_pos;
        while end > 0 && b" \t\r\n\0\x0c".contains(&bytes[end - 1]) {
            end -= 1;
        }
        if !bytes[..end].ends_with(b">>") {
            return Ok(false);
        }
        let min = end.saturating_sub(64 * 1024);
        let (mut i, mut depth) = (end - 2, 1usize);
        while i > min && depth > 0 {
            if i >= min + 2 && bytes[i - 2..i] == *b">>" {
                depth += 1;
                i -= 2;
            } else if i >= min + 2 && bytes[i - 2..i] == *b"<<" {
                depth -= 1;
                i -= 2;
            } else {
                i -= 1;
            }
        }
        if depth != 0 {
            return Ok(false);
        }
        let flags = Self::scan_pdf_dict_flags(&bytes[i..end]);
        if !flags.is_xref {
            return Ok(false);
        }
        anyhow::ensure!(
            !flags.has_encrypt,
            "Encrypted or password-protected PDFs are not supported"
        );
        anyhow::ensure!(!flags.has_lzw, "Unsupported LZWDecode in PDF xref stream");
        anyhow::ensure!(
            !flags.chained_filters,
            "Unsupported chained filters in PDF xref stream"
        );
        Ok(true)
    }

    /// Pre-flights raw trailer `/Encrypt` entries and `/XRef` streams before `Document::load_mem_with_options`.
    fn preflight_pdf_structure(bytes: &[u8]) -> Result<()> {
        let mut t_cursor = 0usize;
        while let Some(rel) = bytes[t_cursor..].windows(7).position(|w| w == b"trailer") {
            let pos = t_cursor + rel;
            t_cursor = pos + 7;
            if pos > 0 && !b"()<>[]{}/% \t\r\n\0\x0c".contains(&bytes[pos - 1]) {
                continue;
            }
            if let Some(dict) = Self::find_following_dict(bytes, t_cursor)
                && Self::scan_pdf_dict_flags(dict).has_encrypt
            {
                anyhow::bail!("Encrypted or password-protected PDFs are not supported");
            }
        }

        let (mut remaining, mut cursor) = (MAX_PDF_TEXT_BYTES as u64, 0usize);
        while let Some(rel) = bytes[cursor..].windows(6).position(|w| w == b"stream") {
            let kw_pos = cursor + rel;
            cursor = kw_pos + 6;
            if kw_pos > 0 && !b"> \t\r\n\0\x0c".contains(&bytes[kw_pos - 1]) {
                continue;
            }
            let stream_start = match bytes.get(cursor) {
                Some(&b'\r') => cursor + usize::from(bytes.get(cursor + 1) == Some(&b'\n')) + 1,
                Some(&b'\n') => cursor + 1,
                _ => continue,
            };
            if Self::inspect_preceding_xref_dict(bytes, kw_pos)?
                && let Some(end_rel) = bytes[stream_start..]
                    .windows(9)
                    .position(|w| w == b"endstream")
            {
                let (n, _) = Self::decode_flate_bounded(
                    &bytes[stream_start..stream_start + end_rel],
                    remaining,
                    false,
                )?;
                remaining = remaining.saturating_sub(n);
                cursor = stream_start + end_rel + 9;
            }
        }
        Ok(())
    }

    fn stream_bytes<'a>(
        stream: &'a Stream,
        remaining: &mut u64,
        capture: bool,
    ) -> Result<Cow<'a, [u8]>> {
        let filters = stream.filters().unwrap_or_default();
        anyhow::ensure!(
            filters.len() <= 1,
            "Unsupported chained PDF stream filters ({} stages)",
            filters.len()
        );
        let bytes: Cow<'a, [u8]> = match filters.first().copied() {
            Some(b"FlateDecode" | b"Fl") => {
                let (n, buf) = Self::decode_flate_bounded(&stream.content, *remaining, capture)?;
                *remaining = remaining.saturating_sub(n);
                return Ok(Cow::Owned(buf));
            }
            Some(b"LZWDecode" | b"LZW" | b"RunLengthDecode" | b"RL") => {
                anyhow::bail!("Unsupported PDF stream filter")
            }
            Some(_) => {
                let limit = usize::try_from(*remaining).unwrap_or(usize::MAX);
                match stream.decompressed_content_with_limit(limit) {
                    Ok(buf) => Cow::Owned(buf),
                    Err(lopdf::Error::Decompress(
                        lopdf::DecompressError::MemoryLimitExceeded { .. },
                    )) => {
                        anyhow::bail!(
                            "PDF stream exceeds maximum allowed size of {MAX_PDF_TEXT_BYTES} bytes"
                        );
                    }
                    Err(_) => Cow::Borrowed(&stream.content),
                }
            }
            None => Cow::Borrowed(&stream.content),
        };
        anyhow::ensure!(
            (bytes.len() as u64) <= *remaining,
            "PDF stream exceeds maximum allowed size of {MAX_PDF_TEXT_BYTES} bytes"
        );
        *remaining = remaining.saturating_sub(bytes.len() as u64);
        Ok(bytes)
    }

    fn preflight_objstm_filter(id: ObjectId, obj: &mut Object) -> Option<(ObjectId, Object)> {
        if let Object::Stream(stream) = obj {
            if stream.dict.has_type(b"ObjStm") {
                let ok = OBJSTM_REMAINING.with(|rem| {
                    let mut b = rem.get();
                    let ok = b != u64::MAX && Self::stream_bytes(stream, &mut b, false).is_ok();
                    rem.set(if ok { b } else { u64::MAX });
                    ok
                });
                if !ok {
                    return None;
                }
            }
            // Return Null so lopdf skips cloning large stream payloads while still reading ObjStm/non-stream objects.
            return Some((id, Object::Null));
        }
        Some((id, obj.clone()))
    }

    fn resolve_inherited_dict<'a>(
        doc: &'a Document,
        start: &'a Dictionary,
        key: &[u8],
    ) -> Option<&'a Dictionary> {
        let (mut cur, mut seen) = (start, HashSet::new());
        for _ in 0..64 {
            if let Some(dict) = subdict(doc, Some(cur), key) {
                return Some(dict);
            }
            let pid = cur.get(b"Parent").and_then(Object::as_reference).ok()?;
            if !seen.insert(pid) {
                return None;
            }
            cur = doc.get_dictionary(pid).ok()?;
        }
        None
    }

    fn extract_pdf_text_bounded(doc: &Document, max_text_bytes: usize) -> Result<String> {
        doc.catalog()
            .and_then(|c| c.get(b"Pages"))
            .context("PDF missing valid /Root catalog or /Pages tree")?;
        let mut walker = PdfWalker {
            doc,
            stream_budget: max_text_bytes as u64,
            max_text_bytes,
            out: String::new(),
            fonts: Vec::new(),
            checked_tu: HashSet::new(),
            visited_xobjs: HashSet::new(),
        };
        for (page_num, page_id) in doc.get_pages() {
            let page_dict = doc
                .get_dictionary(page_id)
                .with_context(|| format!("PDF page {page_num} is not a dictionary"))?;
            let resources = Self::resolve_inherited_dict(doc, page_dict, b"Resources");
            let mut page_bytes = Vec::new();
            for cid in doc.get_page_contents(page_id) {
                let stream = doc
                    .get_object(cid)
                    .and_then(Object::as_stream)
                    .with_context(|| format!("PDF page {page_num} has invalid /Contents stream"))?;
                let dec = Self::stream_bytes(stream, &mut walker.stream_budget, true)?;
                if !page_bytes.is_empty() {
                    page_bytes.push(b'\n');
                }
                page_bytes.extend_from_slice(&dec);
            }
            if !page_bytes.is_empty() {
                walker.walk_stream(&page_bytes, resources, 0)?;
                walker.out.push('\x0c');
            }
        }
        Ok(walker.out)
    }

    pub fn extract_from_bytes(bytes: &[u8], path: Option<&Path>) -> Result<ScrapedPage> {
        Self::preflight_pdf_structure(bytes)?;
        OBJSTM_REMAINING.with(|r| r.set(MAX_PDF_TEXT_BYTES as u64));
        let doc = Document::load_mem_with_options(
            bytes,
            lopdf::LoadOptions {
                filter: Some(Self::preflight_objstm_filter),
                max_decompressed_size: Some(MAX_PDF_TEXT_BYTES),
                ..Default::default()
            },
        )
        .context("Failed to parse PDF document")?;
        anyhow::ensure!(
            OBJSTM_REMAINING.with(|r| r.get()) != u64::MAX,
            "PDF object stream exceeds decompression limits or uses unsupported filters"
        );
        anyhow::ensure!(
            !doc.is_encrypted() && !doc.was_encrypted(),
            "Encrypted or password-protected PDFs are not supported"
        );
        let raw_text = Self::extract_pdf_text_bounded(&doc, MAX_PDF_TEXT_BYTES)?;
        let processed = Self::post_process_text(&raw_text);
        finalize_document_page(
            path,
            "document.pdf",
            "PDF Document",
            Self::extract_title_from_doc(&doc),
            &processed,
            "No readable text found in PDF. This appears to be a scanned image-only PDF without an embedded text layer.",
        )
    }

    fn decode_pdf_text_string(raw: &[u8]) -> String {
        let dec16 = |rest: &[u8], f: fn([u8; 2]) -> u16| {
            let units: Vec<u16> = rest.as_chunks::<2>().0.iter().copied().map(f).collect();
            String::from_utf16_lossy(&units)
        };
        if let Some(rest) = raw.strip_prefix(&[0xFE, 0xFF]) {
            dec16(rest, u16::from_be_bytes)
        } else if let Some(rest) = raw.strip_prefix(&[0xFF, 0xFE]) {
            dec16(rest, u16::from_le_bytes)
        } else {
            String::from_utf8_lossy(raw).into_owned()
        }
    }

    fn extract_title_from_doc(doc: &Document) -> Option<String> {
        let raw = doc
            .trailer
            .get(b"Info")
            .and_then(|o| doc.dereference(o))
            .ok()
            .and_then(|(_, o)| o.as_dict().ok())
            .and_then(|d| d.get(b"Title").and_then(|o| o.as_str()).ok())?;
        let decoded = Self::decode_pdf_text_string(raw).trim().to_string();
        (!decoded.is_empty()).then_some(decoded)
    }

    fn post_process_text(raw: &str) -> String {
        let mut cleaned = String::with_capacity(raw.len());
        let mut lines = raw.lines().peekable();
        while let Some(line) = lines.next() {
            let is_break = line.contains('\x0c');
            let trimmed = line.trim_matches(|c: char| c.is_whitespace() || c == '\x0c');
            if trimmed.is_empty() {
                if !cleaned.ends_with("\n\n") && !cleaned.is_empty() {
                    cleaned.push_str("\n\n");
                }
                continue;
            }
            if trimmed.len() > 1
                && trimmed.ends_with('-')
                && !trimmed[..trimmed.len() - 1].ends_with(char::is_whitespace)
                && lines.peek().is_some_and(|n| !n.trim().is_empty())
            {
                cleaned.push_str(&trimmed[..trimmed.len() - 1]);
            } else {
                cleaned.push_str(trimmed);
                let next_heading = lines.peek().is_some_and(|n| {
                    let nt = n.trim();
                    let d = nt.bytes().take_while(|b| b.is_ascii_digit()).count();
                    nt.starts_with(['#', '•'])
                        || nt.starts_with("- ")
                        || nt.starts_with("* ")
                        || ((1..=3).contains(&d)
                            && nt.len() < 80
                            && nt[d..].starts_with(". ")
                            && nt[d + 2..].chars().next().is_some_and(|c| c.is_uppercase()))
                });
                if is_break || (trimmed.ends_with(['.', ':', '?', '!']) && next_heading) {
                    if !cleaned.ends_with("\n\n") {
                        cleaned.push_str("\n\n");
                    }
                } else {
                    cleaned.push(' ');
                }
            }
        }
        cleaned.trim().to_string()
    }
}

struct EpubExtractor;

impl EpubExtractor {
    fn extract_from_archive(archive: &ZipReader<'_>, path: Option<&Path>) -> Result<ScrapedPage> {
        let opf_path = find_opf_path(archive)?;
        let (title, chapters) = parse_opf(archive, &opf_path)?;
        let (mut md, mut seen) = (String::new(), HashSet::new());

        for chapter_path in chapters {
            if !seen.insert(chapter_path.clone()) {
                continue;
            }
            let cap = archive.remaining_bytes().min(MAX_EPUB_CHAPTER_BYTES);
            if cap == 0 || md.len() >= MAX_ARCHIVE_TOTAL_BYTES {
                break;
            }
            let bytes = match archive.read_file(&chapter_path, cap) {
                Ok(b) => b,
                Err(e) if archive.file_names().any(|n| n == chapter_path) => {
                    return Err(e).with_context(|| {
                        format!("Failed to decompress EPUB chapter '{chapter_path}'")
                    });
                }
                Err(_) => continue,
            };
            let html = String::from_utf8_lossy(&bytes);
            let page_md = html_to_markdown(&html);
            let trimmed = page_md.trim();
            let rem = MAX_ARCHIVE_TOTAL_BYTES.saturating_sub(md.len());
            let slice = &trimmed[..trimmed.floor_char_boundary(rem.min(trimmed.len()))];
            if !slice.is_empty() {
                if !md.is_empty() {
                    md.push_str("\n\n");
                }
                md.push_str(slice);
            }
        }
        finalize_document_page(
            path,
            "document.epub",
            "EPUB Document",
            title,
            &md,
            "No readable text found in EPUB. The file may be empty, image-only, or encrypted with DRM.",
        )
    }
}

fn find_opf_path(archive: &ZipReader) -> Result<String> {
    if let Ok(bytes) = archive.read_file("META-INF/container.xml", MAX_EPUB_XML_BYTES)
        && let Ok(xml) = std::str::from_utf8(&bytes)
    {
        let mut scanner = XmlScanner::new(xml);
        while let Some(ev) = scanner.next_event() {
            if let XmlEvent::Start { name, attrs, .. } = ev
                && xml_local_name(name).eq_ignore_ascii_case("rootfile")
                && let Some(p) = xml_attr(attrs, "full-path")
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            {
                return Ok(p);
            }
        }
    }
    archive
        .file_names()
        .find(|n| ends_with_ascii_case_insensitive(n, ".opf"))
        .map(str::to_string)
        .context("Invalid EPUB: no OPF package file found in archive")
}

fn parse_opf(archive: &ZipReader, opf_path: &str) -> Result<(Option<String>, Vec<String>)> {
    let opf_bytes = archive
        .read_file(opf_path, MAX_EPUB_XML_BYTES)
        .with_context(|| format!("Failed to read OPF file at {opf_path}"))?;
    let opf_xml = std::str::from_utf8(&opf_bytes).context("OPF XML is not valid UTF-8")?;
    let opf_dir = opf_path.rfind('/').map_or("", |i| &opf_path[..=i]);

    let (mut scanner, mut title, mut manifest, mut fallback, mut spine) = (
        XmlScanner::new(opf_xml),
        None,
        HashMap::new(),
        Vec::new(),
        Vec::new(),
    );
    while let Some(ev) = scanner.next_event() {
        let XmlEvent::Start {
            name,
            attrs,
            is_empty,
        } = ev
        else {
            continue;
        };
        let local = xml_local_name(name);
        if local.eq_ignore_ascii_case("title") && title.is_none() && !is_empty {
            let t = scanner.read_text(name);
            title = Some(t.trim().to_string()).filter(|s| !s.is_empty());
        } else if local.eq_ignore_ascii_case("item")
            && manifest.len() < 16_384
            && let (Some(id), Some(href)) = (xml_attr(attrs, "id"), xml_attr(attrs, "href"))
        {
            let (id, href) = (id.trim(), href.trim());
            if !id.is_empty() && !href.is_empty() {
                let mt = xml_attr(attrs, "media-type").unwrap_or_default();
                let is_html = ["html", "xml"]
                    .iter()
                    .any(|m| find_ascii_case_insensitive(mt.trim(), m).is_some())
                    || [".xhtml", ".html", ".htm"]
                        .iter()
                        .any(|e| ends_with_ascii_case_insensitive(href, e));
                if is_html && fallback.len() < MAX_EPUB_CHAPTER_COUNT {
                    fallback.push(href.to_string());
                }
                manifest.insert(id.to_string(), href.to_string());
            }
        } else if local.eq_ignore_ascii_case("itemref")
            && spine.len() < MAX_EPUB_CHAPTER_COUNT
            && let Some(idref) = xml_attr(attrs, "idref")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        {
            spine.push(idref);
        }
    }

    let mut chapters: Vec<String> = spine
        .iter()
        .filter_map(|id| manifest.get(id))
        .map(|h| resolve_epub_path(opf_dir, h))
        .take(MAX_EPUB_CHAPTER_COUNT)
        .collect();
    if chapters.is_empty() {
        chapters = fallback
            .iter()
            .map(|h| resolve_epub_path(opf_dir, h))
            .collect();
    }
    Ok((title, chapters))
}

fn resolve_epub_path(base_dir: &str, href: &str) -> String {
    let clean = href.split(['?', '#']).next().unwrap_or(href);
    let dec = url_decode(clean).unwrap_or(Cow::Borrowed(clean));
    let full = if base_dir.is_empty() || dec.starts_with(['/', '\\']) {
        dec.into_owned()
    } else {
        format!("{}/{}", base_dir.trim_end_matches(['/', '\\']), dec)
    };
    let mut parts = Vec::new();
    for part in full.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn parse_ooxml_core_title(archive: &ZipReader<'_>) -> Option<String> {
    let cap = archive.remaining_bytes().min(1024 * 1024);
    if cap == 0 {
        return None;
    }
    let bytes = archive.read_file("docProps/core.xml", cap).ok()?;
    let xml = std::str::from_utf8(&bytes).ok()?;
    let mut scanner = XmlScanner::new(xml);
    while let Some(ev) = scanner.next_event() {
        if let XmlEvent::Start {
            name,
            is_empty: false,
            ..
        } = ev
            && xml_local_name(name).eq_ignore_ascii_case("title")
        {
            let title = scanner.read_text(name);
            let trimmed = title.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn ooxml_heading_level(style_val: &str) -> Option<u8> {
    let trimmed = style_val.trim();
    if trimmed.eq_ignore_ascii_case("Title") {
        return Some(1);
    }
    if trimmed.eq_ignore_ascii_case("Subtitle") {
        return Some(2);
    }
    if let Some(prefix) = trimmed.get(..7)
        && prefix.eq_ignore_ascii_case("heading")
    {
        return trimmed[7..]
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|lvl| (1..=6).contains(lvl));
    }
    None
}

fn append_bounded_block(dst: &mut String, block: &str, max_bytes: usize) {
    let trimmed = block.trim();
    if trimmed.is_empty() || dst.len() >= max_bytes {
        return;
    }
    let sep = if dst.is_empty() { "" } else { "\n\n" };
    let rem = max_bytes.saturating_sub(dst.len() + sep.len());
    if rem == 0 {
        return;
    }
    let slice = &trimmed[..trimmed.floor_char_boundary(rem.min(trimmed.len()))];
    if !slice.is_empty() {
        dst.push_str(sep);
        dst.push_str(slice);
    }
}

fn push_ooxml_para(out: &mut String, heading: Option<u8>, raw_text: &str, max_bytes: usize) {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return;
    }
    let block = match heading {
        Some(lvl) => {
            let hashes = "#".repeat(lvl as usize);
            let single_line = trimmed.replace(['\r', '\n'], " ");
            format!("{hashes} {single_line}")
        }
        None => trimmed.to_string(),
    };
    append_bounded_block(out, &block, max_bytes);
}

fn extract_ooxml_paragraphs(xml: &str, detect_heading: bool, max_bytes: usize) -> String {
    let mut out = String::new();
    let mut para_stack: Vec<(Option<u8>, String)> = Vec::new();
    let mut skipped_depth = 0usize;
    let mut scanner = XmlScanner::new(xml);

    while let Some(ev) = scanner.next_event() {
        match ev {
            XmlEvent::Start {
                name,
                attrs,
                is_empty,
            } => {
                let local = xml_local_name(name);
                if local.eq_ignore_ascii_case("p") && !is_empty {
                    if para_stack.len() < 16 && skipped_depth == 0 {
                        para_stack.push((None, String::new()));
                    } else {
                        skipped_depth += 1;
                    }
                } else if detect_heading
                    && skipped_depth == 0
                    && local.eq_ignore_ascii_case("pStyle")
                    && let Some((lvl, _)) = para_stack.last_mut()
                    && let Some(val) = xml_attr(attrs, "val")
                    && let Some(parsed) = ooxml_heading_level(&val)
                {
                    *lvl = Some(parsed);
                } else if local.eq_ignore_ascii_case("t") && !is_empty {
                    let text = scanner.read_text(name);
                    if let Some((_, buf)) = para_stack.last_mut() {
                        let rem = max_bytes.saturating_sub(out.len());
                        if buf.len() < rem {
                            buf.push_str(&text);
                        }
                    } else {
                        append_bounded_block(&mut out, &text, max_bytes);
                    }
                } else if local.eq_ignore_ascii_case("tab") {
                    if let Some((_, buf)) = para_stack.last_mut()
                        && buf.len() < max_bytes.saturating_sub(out.len())
                    {
                        buf.push(' ');
                    }
                } else if (local.eq_ignore_ascii_case("br") || local.eq_ignore_ascii_case("cr"))
                    && let Some((_, buf)) = para_stack.last_mut()
                    && buf.len() < max_bytes.saturating_sub(out.len())
                {
                    buf.push('\n');
                }
            }
            XmlEvent::End { name } if xml_local_name(name).eq_ignore_ascii_case("p") => {
                if skipped_depth > 0 {
                    skipped_depth -= 1;
                } else if let Some((heading, raw_text)) = para_stack.pop() {
                    push_ooxml_para(&mut out, heading, &raw_text, max_bytes);
                }
            }
            _ => {}
        }
        if out.len() >= max_bytes {
            break;
        }
    }

    for (heading, raw_text) in para_stack {
        push_ooxml_para(&mut out, heading, &raw_text, max_bytes);
    }
    out
}

struct DocxExtractor;

impl DocxExtractor {
    fn extract_from_archive(archive: &ZipReader<'_>, path: Option<&Path>) -> Result<ScrapedPage> {
        let title = parse_ooxml_core_title(archive);
        let cap = archive.remaining_bytes().min(MAX_OFFICE_XML_BYTES);
        let bytes = archive
            .read_file("word/document.xml", cap)
            .context("Invalid DOCX: missing or oversized word/document.xml")?;
        let xml = String::from_utf8_lossy(&bytes);
        let md = extract_ooxml_paragraphs(&xml, true, MAX_ARCHIVE_TOTAL_BYTES);
        finalize_document_page(
            path,
            "document.docx",
            "Word Document",
            title,
            &md,
            "No readable text found in DOCX document.",
        )
    }
}

fn resolve_pptx_notes_path(archive: &ZipReader<'_>, slide_num: u32) -> Option<String> {
    let rels_path = format!("ppt/slides/_rels/slide{slide_num}.xml.rels");
    let cap = archive.remaining_bytes().min(512 * 1024);
    if cap > 0
        && let Ok(bytes) = archive.read_file(&rels_path, cap)
        && let Ok(xml) = std::str::from_utf8(&bytes)
    {
        let mut scanner = XmlScanner::new(xml);
        while let Some(ev) = scanner.next_event() {
            if let XmlEvent::Start { name, attrs, .. } = ev
                && xml_local_name(name).eq_ignore_ascii_case("Relationship")
                && let Some(rel_type) = xml_attr(attrs, "Type")
                && rel_type.ends_with("/notesSlide")
                && let Some(target) = xml_attr(attrs, "Target")
            {
                let resolved = resolve_epub_path("ppt/slides/", &target);
                if archive.file_names().any(|n| n == resolved) {
                    return Some(resolved);
                }
            }
        }
    }

    let fallback = format!("ppt/notesSlides/notesSlide{slide_num}.xml");
    archive
        .file_names()
        .any(|n| n == fallback)
        .then_some(fallback)
}

struct PptxExtractor;

impl PptxExtractor {
    fn extract_from_archive(archive: &ZipReader<'_>, path: Option<&Path>) -> Result<ScrapedPage> {
        let title = parse_ooxml_core_title(archive);

        let mut slides: Vec<(u32, String)> = archive
            .file_names()
            .filter_map(|name| parse_pptx_slide_number(name).map(|n| (n, name.to_string())))
            .collect();
        anyhow::ensure!(
            !slides.is_empty(),
            "Invalid PPTX: no slides found in archive"
        );
        slides.sort_by_key(|(n, _)| *n);
        slides.truncate(MAX_PPTX_SLIDES);

        let mut md = String::new();
        for (slide_num, slide_path) in slides {
            let cap = archive.remaining_bytes().min(MAX_OFFICE_XML_BYTES);
            if cap == 0 || md.len() >= MAX_ARCHIVE_TOTAL_BYTES {
                break;
            }
            let bytes = archive
                .read_file(&slide_path, cap)
                .with_context(|| format!("Failed to decompress PPTX slide '{slide_path}'"))?;
            let xml = String::from_utf8_lossy(&bytes);
            let slide_text = extract_ooxml_paragraphs(
                &xml,
                false,
                MAX_ARCHIVE_TOTAL_BYTES.saturating_sub(md.len()),
            );

            let notes_text = resolve_pptx_notes_path(archive, slide_num)
                .and_then(|notes_path| {
                    let ncap = archive.remaining_bytes().min(MAX_OFFICE_XML_BYTES);
                    (ncap > 0)
                        .then(|| archive.read_file(&notes_path, ncap).ok())
                        .flatten()
                })
                .map(|nb| {
                    let nxml = String::from_utf8_lossy(&nb);
                    extract_ooxml_paragraphs(
                        &nxml,
                        false,
                        MAX_ARCHIVE_TOTAL_BYTES.saturating_sub(md.len()),
                    )
                })
                .unwrap_or_default();

            if slide_text.trim().is_empty() && notes_text.trim().is_empty() {
                continue;
            }
            let mut section = format!("## Slide {slide_num}");
            if !slide_text.trim().is_empty() {
                section.push_str("\n\n");
                section.push_str(slide_text.trim());
            }
            if !notes_text.trim().is_empty() {
                section.push_str("\n\nNotes:\n");
                section.push_str(notes_text.trim());
            }
            append_bounded_block(&mut md, &section, MAX_ARCHIVE_TOTAL_BYTES);
        }

        finalize_document_page(
            path,
            "document.pptx",
            "PowerPoint Presentation",
            title,
            &md,
            "No readable text found in PPTX presentation.",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;

    fn mk_doc() -> (Document, ObjectId) {
        let mut d = Document::with_version("1.5");
        let pids = d.new_object_id();
        let kids: Vec<Object> = Vec::new();
        d.objects.insert(
            pids,
            dictionary! { "Type" => "Pages", "Count" => 0, "Kids" => kids }.into(),
        );
        let cid = d.add_object(dictionary! { "Type" => "Catalog", "Pages" => pids });
        d.trailer.set("Root", cid);
        (d, pids)
    }

    fn set_kids(d: &mut Document, pids: ObjectId, kids: Vec<ObjectId>) {
        if let Some(Object::Dictionary(p)) = d.objects.get_mut(&pids) {
            p.set("Count", kids.len() as i64);
            p.set(
                "Kids",
                kids.into_iter().map(Object::from).collect::<Vec<_>>(),
            );
        }
    }

    fn z_bytes(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut e, data).unwrap();
        e.finish().unwrap()
    }

    fn save_pdf(d: &mut Document) -> Vec<u8> {
        let mut out = Vec::new();
        d.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn test_post_process_text_and_html_detection() {
        let p = PdfExtractor::post_process_text(
            "Implemen-\ntation done.\n2024 was good. Wait\nDash - keep\n\n",
        );
        assert!(
            p.contains("Implementation done.")
                && p.contains("2024 was good. Wait")
                && p.contains("Dash - keep")
        );
        assert_eq!(PdfExtractor::post_process_text("   \n\n "), "");
        let scraper = WebScraper::new().unwrap();
        let md = "Tutorial mentions <html> and <body> tags.\n# Real Title";
        assert_eq!(
            DocumentLoader::normalize_or_plain_text(&scraper, "/tmp/guide.md", md.into(), || "g"
                .into())
            .0,
            md
        );
    }

    #[test]
    fn test_pdf_bounds_structure_utf16_and_preflight() {
        let pdf_bytes =
            std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/document.pdf")).unwrap();
        let ex = PdfExtractor::extract_from_bytes(&pdf_bytes, None).unwrap();
        for s in [
            "THE HISTORY OF RUST",
            "2006 – Present",
            "Graydon Hoare",
            "Linux & Android",
        ] {
            assert!(ex.content.contains(s), "missing {s}");
        }
        let doc = Document::load_mem(&pdf_bytes).unwrap();
        assert!(
            PdfExtractor::extract_pdf_text_bounded(&doc, 16)
                .unwrap_err()
                .to_string()
                .contains("exceeds maximum")
        );
        assert!(
            PdfExtractor::extract_pdf_text_bounded(&Document::with_version("1.5"), 1024).is_err()
        );

        // Spoofed /Subtype /Image on /Contents must still enforce Flate budget
        let mut bad = z_bytes(&vec![b'A'; 64 * 1024]);
        *bad.last_mut().unwrap() ^= 0xff;
        let (mut bp, bp_p) = mk_doc();
        let sid = bp.add_object(Stream::new(
            dictionary! { "Subtype" => "Image", "Filter" => "FlateDecode" },
            bad,
        ));
        let pid =
            bp.add_object(dictionary! { "Type" => "Page", "Parent" => bp_p, "Contents" => sid });
        set_kids(&mut bp, bp_p, vec![pid]);
        assert!(PdfExtractor::extract_pdf_text_bounded(&bp, 1024).is_err());

        // Null boxes/encodings, blank page, ToUnicode CMap, Form/Image XObjects, unreferenced LZW/chained Metadata
        const CMAP: &[u8] = b"/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n2 beginbfchar\n<0001> <0048>\n<0002> <0069>\nendbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend";
        let (mut d, pages_id) = mk_doc();
        let blank = d.add_object(
            dictionary! { "Type" => "Page", "Parent" => pages_id, "ArtBox" => Object::Null },
        );
        let tu = d.add_object(Stream::new(Dictionary::new(), CMAP.to_vec()));
        let fm = d.add_object(Stream::new(
            dictionary! { "Subtype" => "Form" },
            b"BT /F2 12 Tf (Hello nested Form) Tj 12 0 Td (XObject World) Tj ET".to_vec(),
        ));
        let img = d.add_object(Stream::new(
            dictionary! { "Subtype" => "Image" },
            b"\xff\xd8RAW".to_vec(),
        ));
        let cid = d.add_object(Stream::new(
            Dictionary::new(),
            b"BT /F1 12 Tf <00010002> Tj ET /Img Do /Fm Do".to_vec(),
        ));
        let f1 = dictionary! { "Type" => "Font", "Subtype" => "Type0", "Encoding" => "Identity-H", "ToUnicode" => tu };
        let f2 = dictionary! { "Type" => "Font", "Subtype" => "Type1", "Encoding" => Object::Null, "ToUnicode" => Object::Null };
        let res_d = dictionary! { "Font" => dictionary! { "F1" => f1, "F2" => f2 }, "XObject" => dictionary! { "Img" => img, "Fm" => fm } };
        let p2 = d.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id, "Contents" => cid, "Resources" => res_d });
        d.add_object(Stream::new(
            dictionary! { "Type" => "Metadata", "Filter" => "LZWDecode" },
            b"x".to_vec(),
        ));
        d.add_object(Stream::new(
            dictionary! { "Filter" => vec!["ASCII85Decode".into(), "FlateDecode".into()] },
            b"x".to_vec(),
        ));
        set_kids(&mut d, pages_id, vec![blank, p2]);
        let res = PdfExtractor::extract_from_bytes(&save_pdf(&mut d), None).unwrap();
        assert!(
            res.content.contains("Hi") && res.content.contains("Hello nested Form XObject World")
        );

        // Malformed content stream and deeply nested operand arrays must return Err
        d.objects.insert(
            cid,
            Stream::new(Dictionary::new(), b"BT [(unclosed".to_vec()).into(),
        );
        assert!(PdfExtractor::extract_pdf_text_bounded(&d, 4096).is_err());

        d.objects.insert(
            cid,
            Stream::new(
                Dictionary::new(),
                b"BT /F1 12 Tf [[[[[[[[[[(Deep)]]]]]]]]]] TJ ET".to_vec(),
            )
            .into(),
        );
        assert!(
            PdfExtractor::extract_pdf_text_bounded(&d, 4096)
                .unwrap_err()
                .to_string()
                .contains("operand array nesting")
        );

        // Shared Cell budget across multiple ObjStm objects
        let z1500 = z_bytes(&vec![b' '; 1500]);
        OBJSTM_REMAINING.with(|r| r.set(2048));
        let st_d = dictionary! { "Type" => "ObjStm", "Filter" => "FlateDecode" };
        let (mut o1, mut o2): (Object, Object) = (
            Stream::new(st_d.clone(), z1500.clone()).into(),
            Stream::new(st_d, z1500).into(),
        );
        assert!(PdfExtractor::preflight_objstm_filter((1, 0), &mut o1).is_some());
        assert!(PdfExtractor::preflight_objstm_filter((2, 0), &mut o2).is_none());
        assert_eq!(OBJSTM_REMAINING.with(|r| r.get()), u64::MAX);

        // Raw preflight catches hex-escaped /#58Ref, LZW/chained filters, and trailer/XRef /Encrypt + UTF-16
        for bad_raw in [
            b"%PDF-1.5\n1 0 obj\n<< /Type /#58Ref /Filter /LZWDecode >>\nstream\na\nendstream\nendobj".as_slice(),
            b"%PDF-1.5\n1 0 obj\n<< /Type /#58Ref /Filter [/ASCII85Decode /FlateDecode] >>\nstream\na\nendstream\nendobj".as_slice(),
            b"%PDF-1.5\n1 0 obj\n<< /Type /#58Ref /#45ncrypt 2 0 R >>\nstream\na\nendstream\nendobj".as_slice(),
            b"%PDF-1.4\ntrailer\n<< /Size 2 /Root 1 0 R /#45ncrypt 2 0 R >>".as_slice(),
        ] {
            assert!(PdfExtractor::preflight_pdf_structure(bad_raw).is_err());
        }
        let (mut enc_doc, enc_pages) = mk_doc();
        let enc_p = enc_doc.add_object(dictionary! { "Type" => "Page", "Parent" => enc_pages });
        set_kids(&mut enc_doc, enc_pages, vec![enc_p]);
        let enc_id = enc_doc.add_object(dictionary! {
            "Filter" => "Standard",
            "V" => 2,
            "R" => 3,
            "O" => Object::string_literal(vec![0u8; 32]),
            "U" => Object::string_literal(vec![0u8; 32]),
            "P" => -4
        });
        enc_doc.trailer.set("Encrypt", enc_id);
        assert!(
            PdfExtractor::extract_from_bytes(&save_pdf(&mut enc_doc), None)
                .unwrap_err()
                .to_string()
                .contains("Encrypted")
        );
        assert_eq!(
            PdfExtractor::decode_pdf_text_string(&[0xFE, 0xFF, 0, b'R', 0, b'u', 0, b's', 0, b't']),
            "Rust"
        );
        assert_eq!(
            PdfExtractor::decode_pdf_text_string(&[0xFF, 0xFE, b'O', 0, b'K', 0]),
            "OK"
        );
    }

    #[test]
    fn test_epub_extractor_dedup_lossy_utf8_and_path_resolution() {
        let epub = crate::system::zip::create_test_zip(&[
            ("META-INF/container.xml", br#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#),
            ("OEBPS/content.opf", br#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>The Great Gatsby</dc:title></metadata><manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="ch2.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#),
            ("OEBPS/ch1.xhtml", b"<html><head><title>IgnoredHead</title><style>p{color:red}</style></head><body><h1>Ch1</h1><p>In my younger\xa0years my father gave me advice.</p></body></html>"),
            ("OEBPS/ch2.xhtml", b"<html><body><p>Between West Egg and New York.</p></body></html>"),
        ]);
        let (scraper, tmp) = (
            WebScraper::new().unwrap(),
            crate::fs_util::tempdir().unwrap(),
        );
        let epub_f = tmp.path().join("gatsby.epub");
        std::fs::write(&epub_f, &epub).unwrap();
        let doc = DocumentLoader::load_file(&epub_f, &scraper).unwrap();
        assert_eq!(doc.title.as_deref(), Some("The Great Gatsby"));
        assert!(
            doc.url.starts_with("file://")
                && doc.content.matches("In my younger").count() == 1
                && doc.content.contains("West Egg")
        );
        assert!(!doc.content.contains("IgnoredHead") && !doc.content.contains("color:red"));
        assert_eq!(
            resolve_epub_path("OEBPS/text/", "..\\..\\secret%2ffile.xhtml?v=1#top"),
            "secret/file.xhtml"
        );
        assert_eq!(
            resolve_epub_path("ppt/slides/", "/ppt/notesSlides/notesSlide9.xml"),
            "ppt/notesSlides/notesSlide9.xml"
        );

        let no_ext = tmp.path().join("book_without_ext");
        std::fs::write(&no_ext, &epub).unwrap();
        assert_eq!(
            DocumentLoader::load_file(&no_ext, &scraper)
                .unwrap()
                .title
                .as_deref(),
            Some("The Great Gatsby")
        );

        let html_f = tmp.path().join("article_without_ext");
        std::fs::write(&html_f, "<!DOCTYPE html><html><head><title>Sniffed HTML</title></head><body><p>Hello extensionless HTML document content.</p></body></html>").unwrap();
        let html = DocumentLoader::load_file(&html_f, &scraper).unwrap();
        assert!(
            html.title.as_deref() == Some("Sniffed HTML")
                && html.content.contains("Hello extensionless HTML")
        );

        let (mut mini, pids) = mk_doc();
        let cid = mini.add_object(Stream::new(
            Dictionary::new(),
            b"BT /F1 12 Tf (Hello synthetic PDF extraction test content here) Tj ET".to_vec(),
        ));
        let pid = mini.add_object(dictionary! { "Type" => "Page", "Parent" => pids, "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()], "Contents" => cid });
        set_kids(&mut mini, pids, vec![pid]);
        assert!(PdfExtractor::extract_from_bytes(&save_pdf(&mut mini), None).is_err());

        if let Some(Object::Dictionary(pd)) = mini.objects.get_mut(&pid) {
            pd.set("Resources", dictionary! { "Font" => dictionary! { "F1" => dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" } } });
        }
        let pdf_f = tmp.path().join("paper_without_ext");
        std::fs::write(&pdf_f, save_pdf(&mut mini)).unwrap();
        assert!(
            DocumentLoader::load_file(&pdf_f, &scraper)
                .unwrap()
                .content
                .contains("Hello synthetic PDF")
        );
    }

    #[test]
    fn test_docx_and_pptx_extraction_and_magic_bytes() {
        let (scraper, tmp) = (
            WebScraper::new().unwrap(),
            crate::fs_util::tempdir().unwrap(),
        );

        let docx = crate::system::zip::create_test_zip(&[
            (
                "docProps/core.xml",
                br#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Q4 Architecture Spec</dc:title></cp:coreProperties>"#,
            ),
            (
                "word/document.xml",
                br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Overview &amp; Goals</w:t></w:r></w:p><w:p><w:r><w:t>Zero-dependency Word parsing works cleanly.</w:t></w:r><w:r><w:br/><w:t>Second line in paragraph.</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Details</w:t></w:r></w:p><w:p><w:r><w:t>Additional details here.</w:t></w:r></w:p></w:body></w:document>"#,
            ),
        ]);
        let docx_path = tmp.path().join("spec.docx");
        std::fs::write(&docx_path, &docx).unwrap();
        let loaded_docx = DocumentLoader::load_file(&docx_path, &scraper).unwrap();
        assert_eq!(loaded_docx.title.as_deref(), Some("Q4 Architecture Spec"));
        assert!(loaded_docx.content.contains("# Overview & Goals"));
        assert!(loaded_docx.content.contains("Zero-dependency Word parsing"));
        assert!(loaded_docx.content.contains("## Details"));

        let docx_no_ext = tmp.path().join("spec_without_ext");
        std::fs::write(&docx_no_ext, &docx).unwrap();
        assert_eq!(
            DocumentLoader::load_file(&docx_no_ext, &scraper)
                .unwrap()
                .title
                .as_deref(),
            Some("Q4 Architecture Spec")
        );

        let pptx = crate::system::zip::create_test_zip(&[
            (
                "docProps/core.xml",
                br#"<cp:coreProperties xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Quarterly Deck</dc:title></cp:coreProperties>"#,
            ),
            (
                "ppt/slides/slide10.xml",
                br#"<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Final roadmap milestones</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
            ),
            (
                "ppt/slides/slide2.xml",
                br#"<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Early latency metrics</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
            ),
            (
                "ppt/slides/_rels/slide2.xml.rels",
                br#"<Relationships><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide" Target="../notesSlides/notesSlide9.xml"/></Relationships>"#,
            ),
            (
                "ppt/notesSlides/notesSlide9.xml",
                br#"<p:notes xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:p><a:r><a:t>Mention p99 benchmark numbers.</a:t></a:r></a:p></p:notes>"#,
            ),
        ]);
        let pptx_path = tmp.path().join("deck.pptx");
        std::fs::write(&pptx_path, &pptx).unwrap();
        let loaded_pptx = DocumentLoader::load_file(&pptx_path, &scraper).unwrap();
        assert_eq!(loaded_pptx.title.as_deref(), Some("Quarterly Deck"));
        let pos_2 = loaded_pptx.content.find("## Slide 2").unwrap();
        let pos_10 = loaded_pptx.content.find("## Slide 10").unwrap();
        assert!(pos_2 < pos_10);
        assert!(loaded_pptx.content.contains("Early latency metrics"));
        assert!(
            loaded_pptx
                .content
                .contains("Notes:\nMention p99 benchmark numbers.")
        );
        assert!(loaded_pptx.content.contains("Final roadmap milestones"));

        let pptx_no_ext = tmp.path().join("deck_without_ext");
        std::fs::write(&pptx_no_ext, &pptx).unwrap();
        assert_eq!(
            DocumentLoader::load_file(&pptx_no_ext, &scraper)
                .unwrap()
                .title
                .as_deref(),
            Some("Quarterly Deck")
        );

        let bad_docx = tmp.path().join("corrupt.docx");
        std::fs::write(&bad_docx, b"not a zip").unwrap();
        assert!(DocumentLoader::load_file(&bad_docx, &scraper).is_err());

        let deep_xml = format!(
            r#"<w:document><w:body><w:p><w:pPr><w:pStyle w:val="HEADING1"/></w:pPr>{}{}<w:t>KeepHeading</w:t></w:p><w:p><w:pPr><w:pStyle w:val="heading 2"/></w:pPr><w:r><w:t>EOF"#,
            "<w:p>".repeat(18),
            "</w:p>".repeat(18),
        );
        let parsed_deep = extract_ooxml_paragraphs(&deep_xml, true, 4096);
        assert!(parsed_deep.contains("# KeepHeading"));
        assert!(parsed_deep.contains("## EOF"));
    }
}
