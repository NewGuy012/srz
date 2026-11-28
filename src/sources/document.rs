use crate::fs_util::read_file_bytes_limited;
use crate::render;
use crate::scraper::{ScrapedPage, WebScraper, bytes_to_lossy_utf8, clean_text, html_to_markdown};
use crate::system::text_util::{
    XmlEvent, XmlScanner, find_ascii_case_insensitive, url_decode, xml_attr, xml_local_name,
};
use crate::system::zip::ZipReader;
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_PDF_TEXT_BYTES: usize = 50 * 1024 * 1024;
const MAX_EPUB_XML_BYTES: usize = 5 * 1024 * 1024;
const MAX_EPUB_CHAPTER_BYTES: usize = 15 * 1024 * 1024;
const MAX_EPUB_TOTAL_BYTES: usize = 50 * 1024 * 1024;
const MAX_EPUB_CHAPTER_COUNT: usize = 2000;

struct BoundedIoWriter {
    buf: Vec<u8>,
    max_bytes: usize,
    exceeded: bool,
}

impl std::io::Write for BoundedIoWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.buf.len().saturating_add(data.len()) > self.max_bytes {
            self.exceeded = true;
            return Err(std::io::Error::other("PDF text limit exceeded"));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct CountingSink(u64);

impl std::io::Write for CountingSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len() as u64);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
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
    if word_count < 5 {
        let path_str = path
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "provided document".to_string());
        anyhow::bail!("{empty_msg} ({path_str})");
    }
    let title = explicit_title
        .filter(|t| !t.trim().is_empty())
        .or_else(|| {
            path.and_then(|p| p.file_stem())
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| default_title.to_string());
    let url = path
        .map(|p| format!("file://{}", p.display()))
        .unwrap_or_else(|| format!("file://{default_filename}"));

    Ok(ScrapedPage {
        url,
        title: Some(title),
        content,
        word_count,
    })
}

fn looks_like_pdf(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(1024)]
        .windows(5)
        .any(|w| w == b"%PDF-")
}

fn looks_like_epub(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"PK\x03\x04") {
        return false;
    }
    let Ok(archive) = ZipReader::new(bytes) else {
        return false;
    };
    if let Ok(mt) = archive.read_file("mimetype", 128)
        && mt.trim_ascii() == b"application/epub+zip"
    {
        return true;
    }
    archive.file_names().any(|n| n == "META-INF/container.xml")
}

pub struct DocumentLoader;

impl DocumentLoader {
    /// Validates and loads a local document (PDF, EPUB, HTML, Markdown, or plain text).
    pub fn load_file(path: &Path, scraper: &WebScraper) -> Result<ScrapedPage> {
        let fallback_title = || {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Local File".to_string())
        };

        let bytes = read_file_bytes_limited(path, MAX_FILE_BYTES, false, "Document")?;
        let is_pdf_ext = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
        let is_epub_ext = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("epub"));

        let page = if is_pdf_ext || (!is_epub_ext && looks_like_pdf(&bytes)) {
            PdfExtractor::extract_from_bytes(&bytes, Some(path))?
        } else if is_epub_ext || looks_like_epub(&bytes) {
            EpubExtractor::extract_from_bytes(&bytes, Some(path))?
        } else {
            let raw = bytes_to_lossy_utf8(bytes);
            let (content, word_count, title) = Self::normalize_or_plain_text(
                scraper,
                &path.display().to_string(),
                raw,
                fallback_title,
            );
            if content.trim().is_empty() {
                anyhow::bail!("File {:?} is empty.", path);
            }
            ScrapedPage {
                url: format!("file://{}", path.display()),
                title: Some(title),
                content,
                word_count,
            }
        };

        Ok(page)
    }

    /// Extracts clean text, word count, and title from raw string content, normalizing HTML if detected.
    pub fn normalize_or_plain_text(
        scraper: &WebScraper,
        source: &str,
        raw: String,
        fallback_title: impl FnOnce() -> String,
    ) -> (String, usize, String) {
        let path = Path::new(source);
        let is_markdown = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"));
        let prefix = &raw[..raw.floor_char_boundary(raw.len().min(2048))];
        let trimmed_prefix = prefix.trim_start();
        let looks_like_html = render::is_html_path(path)
            || (!is_markdown
                && (find_ascii_case_insensitive(trimmed_prefix, "<!doctype").is_some()
                    || find_ascii_case_insensitive(trimmed_prefix, "<html").is_some()
                    || find_ascii_case_insensitive(trimmed_prefix, "<body").is_some()));

        if looks_like_html && let Ok(norm) = scraper.normalize(source, &raw) {
            let t = norm.title.unwrap_or_else(fallback_title);
            (norm.content, norm.word_count, t)
        } else {
            let words = raw.split_whitespace().count();
            (raw, words, fallback_title())
        }
    }
}

pub struct PdfExtractor;

impl PdfExtractor {
    pub fn extract_file(path: &Path) -> Result<ScrapedPage> {
        let bytes = read_file_bytes_limited(path, MAX_FILE_BYTES, false, "PDF")?;
        Self::extract_from_bytes(&bytes, Some(path))
    }

    fn count_flate_decompressed(data: &[u8], remaining: u64) -> Result<u64> {
        use std::io::Read;
        let mut sink = CountingSink(0);
        let mut zdec = flate2::read::ZlibDecoder::new(data).take(remaining + 1);
        let zres = std::io::copy(&mut zdec, &mut sink);
        if zres.is_err() && sink.0 == 0 && data.len() > 2 {
            let mut rdec = flate2::read::DeflateDecoder::new(&data[2..]).take(remaining + 1);
            let _ = std::io::copy(&mut rdec, &mut sink);
        }
        if sink.0 > remaining {
            anyhow::bail!(
                "Decompressed PDF stream data exceeds maximum allowed size of {} bytes",
                MAX_PDF_TEXT_BYTES
            );
        }
        Ok(sink.0)
    }

    fn decode_pdf_name(raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(raw.len());
        let mut i = 0;
        while i < raw.len() {
            if raw[i] == b'#'
                && i + 2 < raw.len()
                && let (Some(h1), Some(h2)) = (
                    (raw[i + 1] as char).to_digit(16),
                    (raw[i + 2] as char).to_digit(16),
                )
            {
                out.push(((h1 << 4) | h2) as u8);
                i += 3;
                continue;
            }
            out.push(raw[i]);
            i += 1;
        }
        out
    }

    fn find_preceding_stream_dict(bytes: &[u8], stream_kw_pos: usize) -> Option<&[u8]> {
        let mut end = stream_kw_pos;
        loop {
            while end > 0 && matches!(bytes[end - 1], b' ' | b'\t' | b'\r' | b'\n' | 0 | 0x0c) {
                end -= 1;
            }
            if end >= 4 && &bytes[end - 2..end] == b">>" {
                break;
            }
            let line_start = bytes[..end]
                .iter()
                .rposition(|&b| b == b'\n' || b == b'\r')?
                + 1;
            if bytes[line_start..end].starts_with(b"%") {
                end = line_start;
                continue;
            }
            return None;
        }

        let min_start = end.saturating_sub(64 * 1024);
        let (mut i, mut depth) = (end - 3, 1usize);
        loop {
            if bytes[i..].starts_with(b">>") {
                depth += 1;
                if i < min_start + 2 {
                    break;
                }
                i -= 2;
                continue;
            }
            if bytes[i..].starts_with(b"<<") {
                depth -= 1;
                if depth == 0 {
                    return Some(&bytes[i..end]);
                }
                if i < min_start + 2 {
                    break;
                }
                i -= 2;
                continue;
            }
            if i == min_start {
                break;
            }
            i -= 1;
        }
        None
    }

    fn inspect_raw_stream_dict(dict: &[u8]) -> (bool, bool, bool) {
        let (mut is_obj_or_xref, mut has_lzw, mut chained) = (false, false, false);
        let (mut i, mut after_filter, mut in_arr, mut arr_count) = (0, false, false, 0usize);
        let is_delim = |b: u8| {
            matches!(
                b,
                b'(' | b')'
                    | b'<'
                    | b'>'
                    | b'['
                    | b']'
                    | b'{'
                    | b'}'
                    | b'/'
                    | b'%'
                    | b' '
                    | b'\t'
                    | b'\r'
                    | b'\n'
                    | 0
                    | 0x0c
            )
        };

        while i < dict.len() {
            match dict[i] {
                b'(' => {
                    i += 1;
                    while i < dict.len() {
                        if dict[i] == b'\\' {
                            i += 2;
                        } else if dict[i] == b')' {
                            i += 1;
                            break;
                        } else {
                            i += 1;
                        }
                    }
                }
                b'[' if after_filter => {
                    in_arr = true;
                    after_filter = false;
                    arr_count = 0;
                    i += 1;
                }
                b']' if in_arr => {
                    chained |= arr_count > 1;
                    in_arr = false;
                    i += 1;
                }
                b'/' => {
                    let start = i + 1;
                    let mut end = start;
                    while end < dict.len() && !is_delim(dict[end]) {
                        end += 1;
                    }
                    let name = Self::decode_pdf_name(&dict[start..end]);
                    is_obj_or_xref |= name == b"ObjStm" || name == b"XRef";
                    has_lzw |= name == b"LZWDecode";
                    if in_arr {
                        arr_count += 1;
                    } else {
                        after_filter = name == b"Filter";
                    }
                    i = end;
                }
                b => {
                    if after_filter && !matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0 | 0x0c) {
                        after_filter = false;
                    }
                    i += 1;
                }
            }
        }
        (
            is_obj_or_xref,
            has_lzw,
            chained || (in_arr && arr_count > 1),
        )
    }

    fn check_stream_filters_and_budget(
        stream: &pdf_extract::Stream,
        remaining: &mut u64,
    ) -> Result<()> {
        let Ok(filters) = stream.filters() else {
            return Ok(());
        };
        if filters.len() > 1 {
            anyhow::bail!(
                "Unsupported chained PDF stream filters in preflight ({} stages)",
                filters.len()
            );
        }
        match filters.first().copied() {
            Some(b"FlateDecode") => {
                let decoded = Self::count_flate_decompressed(&stream.content, *remaining)?;
                *remaining = remaining.saturating_sub(decoded);
            }
            Some(b"LZWDecode") => {
                anyhow::bail!("Unsupported unbounded LZWDecode PDF stream in preflight");
            }
            _ => {}
        }
        Ok(())
    }

    /// Pre-flights raw `/XRef` and `/ObjStm` streams (including hex-escaped names) before `Document::load_mem_with_options`.
    fn preflight_raw_object_streams(bytes: &[u8]) -> Result<()> {
        let mut remaining = MAX_PDF_TEXT_BYTES as u64;
        let mut cursor = 0;

        while let Some(rel) = bytes[cursor..].windows(6).position(|w| w == b"stream") {
            let kw_pos = cursor + rel;
            cursor = kw_pos + 6;
            if kw_pos > 0
                && !matches!(
                    bytes[kw_pos - 1],
                    b'>' | b' ' | b'\t' | b'\r' | b'\n' | 0 | 0x0c
                )
            {
                continue;
            }
            let mut stream_start = kw_pos + 6;
            match bytes.get(stream_start) {
                Some(&b'\r') => {
                    stream_start += 1;
                    if bytes.get(stream_start) == Some(&b'\n') {
                        stream_start += 1;
                    }
                }
                Some(&b'\n') => stream_start += 1,
                _ => continue,
            }
            let Some(dict) = Self::find_preceding_stream_dict(bytes, kw_pos) else {
                continue;
            };
            let (is_obj_or_xref, has_lzw, chained) = Self::inspect_raw_stream_dict(dict);
            if !is_obj_or_xref {
                continue;
            }
            if has_lzw {
                anyhow::bail!("Unsupported unbounded LZWDecode in PDF object/xref stream");
            }
            if chained {
                anyhow::bail!("Unsupported chained filters in PDF object/xref stream");
            }
            if let Some(end_rel) = bytes[stream_start..]
                .windows(9)
                .position(|w| w == b"endstream")
            {
                let slice = &bytes[stream_start..stream_start + end_rel];
                let decoded = Self::count_flate_decompressed(slice, remaining)?;
                remaining = remaining.saturating_sub(decoded);
                cursor = stream_start + end_rel + 9;
            }
        }
        Ok(())
    }

    fn preflight_objstm_filter(
        id: (u32, u16),
        obj: &mut pdf_extract::Object,
    ) -> Option<((u32, u16), pdf_extract::Object)> {
        if let pdf_extract::Object::Stream(stream) = obj {
            if stream.dict.has_type(b"ObjStm") {
                let mut budget = MAX_PDF_TEXT_BYTES as u64;
                if Self::check_stream_filters_and_budget(stream, &mut budget).is_err() {
                    stream.dict.remove(b"Type");
                    stream.dict.set("SrzPreflightBlocked", true);
                    stream.content.clear();
                }
            }
            // `lopdf::reader` ignores the returned `Object` for direct stream entries
            // and never puts `Stream` inside an `ObjStm`, avoiding cloning large payloads.
            return Some((id, pdf_extract::Object::Null));
        }
        Some((id, obj.clone()))
    }

    fn verify_pdf_stream_budgets(doc: &pdf_extract::Document, max_bytes: usize) -> Result<()> {
        let mut remaining = max_bytes as u64;
        let mut protected_ids = HashSet::new();

        for obj in doc.objects.values() {
            let dict = match obj {
                pdf_extract::Object::Dictionary(d) => d,
                pdf_extract::Object::Stream(s) => &s.dict,
                _ => continue,
            };
            if let Ok(contents) = dict.get(b"Contents") {
                match contents {
                    pdf_extract::Object::Reference(id) => {
                        protected_ids.insert(*id);
                    }
                    pdf_extract::Object::Array(arr) => {
                        for item in arr {
                            if let Ok(id) = item.as_reference() {
                                protected_ids.insert(id);
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Ok(id) = dict.get(b"ToUnicode").and_then(|o| o.as_reference()) {
                protected_ids.insert(id);
            }
        }

        for (&obj_id, obj) in &doc.objects {
            let pdf_extract::Object::Stream(stream) = obj else {
                continue;
            };
            let is_unreferenced_image = !protected_ids.contains(&obj_id)
                && stream
                    .dict
                    .get(b"Subtype")
                    .and_then(|o| o.as_name())
                    .is_ok_and(|n| n == b"Image");
            if is_unreferenced_image {
                continue;
            }
            Self::check_stream_filters_and_budget(stream, &mut remaining)?;
        }
        Ok(())
    }

    fn resolve_inherited_obj<'a>(
        doc: &'a pdf_extract::Document,
        start: &'a pdf_extract::Dictionary,
        key: &[u8],
    ) -> Option<&'a pdf_extract::Object> {
        let mut cur = start;
        let mut seen = HashSet::new();
        for _ in 0..64 {
            if let Ok(obj) = cur.get(key) {
                return doc.dereference(obj).ok().map(|(_, resolved)| resolved);
            }
            let parent_id = cur
                .get(b"Parent")
                .and_then(pdf_extract::Object::as_reference)
                .ok()?;
            if !seen.insert(parent_id) {
                return None;
            }
            cur = doc.get_dictionary(parent_id).ok()?;
        }
        None
    }

    fn is_valid_rect(doc: &pdf_extract::Document, obj: &pdf_extract::Object) -> bool {
        matches!(
            obj,
            pdf_extract::Object::Array(arr)
                if arr.len() >= 4
                    && arr[..4].iter().all(|item| {
                        doc.dereference(item).is_ok_and(|(_, v)| {
                            matches!(
                                v,
                                pdf_extract::Object::Integer(_) | pdf_extract::Object::Real(_)
                            )
                        })
                    })
        )
    }

    fn validate_content_resources(
        doc: &pdf_extract::Document,
        page_num: u32,
        content_bytes: &[u8],
        resources: Option<&pdf_extract::Dictionary>,
        depth: usize,
    ) -> Result<()> {
        if depth > 16 {
            anyhow::bail!("PDF page {page_num} XObject nesting exceeded depth limit");
        }
        let Ok(content) = pdf_extract::content::Content::decode(content_bytes) else {
            return Ok(());
        };
        for op in &content.operations {
            match op.operator.as_str() {
                "Tf" => {
                    let name = op
                        .operands
                        .first()
                        .and_then(|o| o.as_name().ok())
                        .with_context(|| format!("PDF page {page_num} has malformed Tf operand"))?;
                    let fonts = resources
                        .and_then(|r| r.get(b"Font").ok())
                        .and_then(|o| doc.dereference(o).ok())
                        .and_then(|(_, o)| o.as_dict().ok())
                        .with_context(|| format!("PDF page {page_num} missing /Font resources"))?;
                    let font_dict = fonts
                        .get(name)
                        .and_then(|o| doc.dereference(o))
                        .and_then(|(_, o)| o.as_dict())
                        .with_context(|| format!("PDF page {page_num} missing referenced font"))?;
                    if let Ok(tu) = font_dict.get(b"ToUnicode") {
                        let ok = doc.dereference(tu).is_ok_and(|(_, o)| {
                            matches!(o, pdf_extract::Object::Stream(_))
                                || matches!(o, pdf_extract::Object::Name(n) if n == b"Identity-H")
                        });
                        if !ok {
                            anyhow::bail!("PDF page {page_num} has unsupported /ToUnicode CMap");
                        }
                    }
                    if let Ok(enc) = font_dict.get(b"Encoding")
                        && !doc.dereference(enc).is_ok_and(|(_, o)| {
                            matches!(
                                o,
                                pdf_extract::Object::Name(_)
                                    | pdf_extract::Object::Dictionary(_)
                                    | pdf_extract::Object::Stream(_)
                            )
                        })
                    {
                        anyhow::bail!("PDF page {page_num} has unsupported font /Encoding");
                    }
                    if font_dict
                        .get(b"Subtype")
                        .and_then(pdf_extract::Object::as_name)
                        .is_ok_and(|n| n == b"Type0")
                    {
                        let has_desc = font_dict
                            .get(b"DescendantFonts")
                            .and_then(|o| doc.dereference(o))
                            .is_ok_and(|(_, o)| {
                                matches!(o, pdf_extract::Object::Array(a) if !a.is_empty() && doc.dereference(&a[0]).is_ok_and(|(_, d)| d.as_dict().is_ok()))
                            });
                        if !has_desc || font_dict.get(b"Encoding").is_err() {
                            anyhow::bail!("PDF page {page_num} has incomplete Type0 font");
                        }
                    }
                }
                "Do" => {
                    let name = op
                        .operands
                        .first()
                        .and_then(|o| o.as_name().ok())
                        .with_context(|| format!("PDF page {page_num} has malformed Do operand"))?;
                    let xobjects = resources
                        .and_then(|r| r.get(b"XObject").ok())
                        .and_then(|o| doc.dereference(o).ok())
                        .and_then(|(_, o)| o.as_dict().ok())
                        .with_context(|| {
                            format!("PDF page {page_num} missing /XObject resources")
                        })?;
                    let xobj = xobjects
                        .get(name)
                        .and_then(|o| doc.dereference(o))
                        .and_then(|(_, o)| o.as_stream())
                        .with_context(|| {
                            format!("PDF page {page_num} missing referenced XObject")
                        })?;
                    if xobj
                        .dict
                        .get(b"Subtype")
                        .and_then(pdf_extract::Object::as_name)
                        .is_ok_and(|n| n == b"Form")
                        && let Ok(sub_bytes) = xobj.decompressed_content()
                    {
                        let sub_res = xobj
                            .dict
                            .get(b"Resources")
                            .ok()
                            .and_then(|o| doc.dereference(o).ok())
                            .and_then(|(_, o)| o.as_dict().ok())
                            .or(resources);
                        Self::validate_content_resources(
                            doc,
                            page_num,
                            &sub_bytes,
                            sub_res,
                            depth + 1,
                        )?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn validate_pdf_structure(doc: &pdf_extract::Document) -> Result<()> {
        let root_id = doc
            .trailer
            .get(b"Root")
            .and_then(pdf_extract::Object::as_reference)
            .context("PDF trailer missing valid /Root reference")?;
        let catalog = doc
            .get_dictionary(root_id)
            .context("PDF /Root catalog is not a valid dictionary")?;
        let pages_id = catalog
            .get(b"Pages")
            .and_then(pdf_extract::Object::as_reference)
            .context("PDF catalog missing valid /Pages reference")?;
        doc.get_dictionary(pages_id)
            .context("PDF /Pages root is not a valid dictionary")?;

        for (page_num, page_id) in doc.get_pages() {
            let page_dict = doc
                .get_dictionary(page_id)
                .with_context(|| format!("PDF page {page_num} is not a dictionary"))?;
            let media_box = Self::resolve_inherited_obj(doc, page_dict, b"MediaBox")
                .with_context(|| format!("PDF page {page_num} missing /MediaBox"))?;
            if !Self::is_valid_rect(doc, media_box) {
                anyhow::bail!("PDF page {page_num} has malformed /MediaBox");
            }
            if let Ok(art) = page_dict.get(b"ArtBox")
                && !doc
                    .dereference(art)
                    .is_ok_and(|(_, o)| Self::is_valid_rect(doc, o))
            {
                anyhow::bail!("PDF page {page_num} has malformed /ArtBox");
            }
            let content_bytes = doc
                .get_page_content(page_id)
                .with_context(|| format!("PDF page {page_num} has unreadable /Contents"))?;
            let resources = Self::resolve_inherited_obj(doc, page_dict, b"Resources")
                .and_then(|o| o.as_dict().ok());
            Self::validate_content_resources(doc, page_num, &content_bytes, resources, 0)?;
        }

        Ok(())
    }

    fn extract_pdf_text_bounded(
        doc: &pdf_extract::Document,
        max_text_bytes: usize,
    ) -> Result<String> {
        Self::verify_pdf_stream_budgets(doc, max_text_bytes)?;
        Self::validate_pdf_structure(doc)?;
        let mut writer = BoundedIoWriter {
            buf: Vec::new(),
            max_bytes: max_text_bytes,
            exceeded: false,
        };
        let extract_res = {
            let writer_ref: &mut dyn std::io::Write = &mut writer;
            let mut output = pdf_extract::PlainTextOutput::new(writer_ref);
            pdf_extract::output_doc(doc, &mut output)
        };
        if writer.exceeded {
            anyhow::bail!(
                "Extracted PDF text exceeds maximum allowed size of {} bytes",
                max_text_bytes
            );
        }
        extract_res.context("Failed to extract text layer from PDF document")?;
        String::from_utf8(writer.buf).context("Extracted PDF text was not valid UTF-8")
    }

    pub fn extract_from_bytes(bytes: &[u8], path: Option<&Path>) -> Result<ScrapedPage> {
        Self::preflight_raw_object_streams(bytes)?;
        let mut doc = pdf_extract::Document::load_mem_with_options(
            bytes,
            pdf_extract::LoadOptions::with_filter(Self::preflight_objstm_filter),
        )
        .context("Failed to parse PDF document")?;
        if doc.objects.values().any(|o| {
            matches!(
                o,
                pdf_extract::Object::Stream(s) if s.dict.get(b"SrzPreflightBlocked").is_ok()
            )
        }) {
            anyhow::bail!(
                "PDF object stream exceeds decompression limits or uses unsupported filters"
            );
        }
        if doc.is_encrypted()
            && let Err(err) = doc.decrypt("")
        {
            anyhow::bail!("PDF is password-protected or encrypted ({err})");
        }
        let raw_text = Self::extract_pdf_text_bounded(&doc, MAX_PDF_TEXT_BYTES)?;
        let title = Self::extract_title_from_doc(&doc);
        let processed = Self::post_process_text(&raw_text);
        finalize_document_page(
            path,
            "document.pdf",
            "PDF Document",
            title,
            &processed,
            "No readable text found in PDF. This appears to be a scanned image-only PDF without an embedded text layer.",
        )
    }

    fn decode_pdf_text_string(raw: &[u8]) -> String {
        let decode_utf16 = |rest: &[u8], to_u16: fn([u8; 2]) -> u16| {
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(to_u16)
                .collect();
            String::from_utf16_lossy(&units)
        };
        if let Some(rest) = raw.strip_prefix(&[0xFE, 0xFF]) {
            decode_utf16(rest, u16::from_be_bytes)
        } else if let Some(rest) = raw.strip_prefix(&[0xFF, 0xFE]) {
            decode_utf16(rest, u16::from_le_bytes)
        } else {
            String::from_utf8_lossy(raw).into_owned()
        }
    }

    fn extract_title_from_doc(doc: &pdf_extract::Document) -> Option<String> {
        let info = doc
            .trailer
            .get(b"Info")
            .and_then(|obj| doc.dereference(obj))
            .ok()?;
        let dict = info.1.as_dict().ok()?;
        let raw = dict.get(b"Title").and_then(|o| o.as_str()).ok()?;
        let decoded = Self::decode_pdf_text_string(raw).trim().to_string();
        (!decoded.is_empty()).then_some(decoded)
    }

    fn looks_like_numbered_heading(nt: &str) -> bool {
        let digits = nt.bytes().take_while(|b| b.is_ascii_digit()).count();
        if !(1..=3).contains(&digits) || nt.len() >= 80 {
            return false;
        }
        let rest = &nt[digits..];
        rest.starts_with(". ") && rest[2..].chars().next().is_some_and(|c| c.is_uppercase())
    }

    fn post_process_text(raw: &str) -> String {
        let mut cleaned = String::with_capacity(raw.len());
        let mut lines = raw.lines().peekable();

        while let Some(line) = lines.next() {
            let is_page_break = line.contains('\x0c');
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
                let next_is_heading_or_start = lines.peek().is_some_and(|n| {
                    let nt = n.trim();
                    nt.starts_with(['#', '•'])
                        || nt.starts_with("- ")
                        || nt.starts_with("* ")
                        || Self::looks_like_numbered_heading(nt)
                });

                if is_page_break {
                    if !cleaned.ends_with("\n\n") {
                        cleaned.push_str("\n\n");
                    }
                } else if trimmed.ends_with(['.', ':', '?', '!']) && next_is_heading_or_start {
                    cleaned.push_str("\n\n");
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
    fn extract_from_bytes(bytes: &[u8], path: Option<&Path>) -> Result<ScrapedPage> {
        let archive = ZipReader::new(bytes).context("Failed to open EPUB as zip archive")?;
        let opf_path = find_opf_path(&archive)?;
        let (title, chapters) = parse_opf(&archive, &opf_path)?;

        let mut book_markdown = String::new();
        let mut total_decompressed: usize = 0;
        let mut seen_chapters = HashSet::new();

        for chapter_path in chapters {
            if !seen_chapters.insert(chapter_path.clone()) {
                continue;
            }
            let raw_cap = MAX_EPUB_TOTAL_BYTES
                .saturating_sub(total_decompressed)
                .min(MAX_EPUB_CHAPTER_BYTES);
            if raw_cap == 0 || book_markdown.len() >= MAX_EPUB_TOTAL_BYTES {
                break;
            }
            let file_bytes = match archive.read_file(&chapter_path, raw_cap) {
                Ok(b) => b,
                Err(e) => {
                    if archive.file_names().any(|n| n == chapter_path) {
                        return Err(e).with_context(|| {
                            format!("Failed to decompress EPUB chapter '{chapter_path}'")
                        });
                    }
                    continue;
                }
            };
            total_decompressed = total_decompressed.saturating_add(file_bytes.len());
            let html = String::from_utf8_lossy(&file_bytes);
            let md = html_to_markdown(&html);
            let trimmed = md.trim();
            let remaining = MAX_EPUB_TOTAL_BYTES.saturating_sub(book_markdown.len());
            let slice = &trimmed[..trimmed.floor_char_boundary(remaining.min(trimmed.len()))];
            if !slice.is_empty() {
                if !book_markdown.is_empty() {
                    book_markdown.push_str("\n\n");
                }
                book_markdown.push_str(slice);
            }
        }

        finalize_document_page(
            path,
            "document.epub",
            "EPUB Document",
            title,
            &book_markdown,
            "No readable text found in EPUB. The file may be empty, image-only, or encrypted with DRM.",
        )
    }
}

fn find_opf_path(archive: &ZipReader) -> Result<String> {
    if let Ok(xml_bytes) = archive.read_file("META-INF/container.xml", MAX_EPUB_XML_BYTES)
        && let Ok(xml) = std::str::from_utf8(&xml_bytes)
        && let Some(path) = parse_container_xml(xml)
    {
        return Ok(path);
    }

    for name in archive.file_names() {
        if crate::system::text_util::ends_with_ascii_case_insensitive(name, ".opf") {
            return Ok(name.to_string());
        }
    }

    anyhow::bail!("Invalid EPUB: no OPF package file found in archive")
}

fn parse_container_xml(xml: &str) -> Option<String> {
    let mut scanner = XmlScanner::new(xml);
    while let Some(ev) = scanner.next_event() {
        if let XmlEvent::Start { name, attrs, .. } = ev
            && xml_local_name(name).eq_ignore_ascii_case("rootfile")
            && let Some(val) = xml_attr(attrs, "full-path")
        {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn parse_opf(archive: &ZipReader, opf_path: &str) -> Result<(Option<String>, Vec<String>)> {
    let opf_bytes = archive
        .read_file(opf_path, MAX_EPUB_XML_BYTES)
        .with_context(|| format!("Failed to read OPF file at {}", opf_path))?;
    let opf_xml = std::str::from_utf8(&opf_bytes).context("OPF XML is not valid UTF-8")?;

    let opf_dir = match opf_path.rfind('/') {
        Some(idx) => &opf_path[..=idx],
        None => "",
    };

    const MAX_EPUB_MANIFEST_ITEMS: usize = 16_384;
    let mut scanner = XmlScanner::new(opf_xml);
    let mut title: Option<String> = None;
    let mut manifest: HashMap<String, String> = HashMap::new();
    let mut manifest_order: Vec<(String, String)> = Vec::new();
    let mut spine: Vec<String> = Vec::new();

    while let Some(ev) = scanner.next_event() {
        if let XmlEvent::Start {
            name,
            attrs,
            is_empty,
        } = ev
        {
            let local = xml_local_name(name);
            if local.eq_ignore_ascii_case("title") && title.is_none() && !is_empty {
                let text = scanner.read_text(name);
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    title = Some(trimmed.to_string());
                }
            } else if local.eq_ignore_ascii_case("item") {
                if manifest.len() < MAX_EPUB_MANIFEST_ITEMS
                    && let (Some(id), Some(href)) = (xml_attr(attrs, "id"), xml_attr(attrs, "href"))
                {
                    let (id, href) = (id.trim(), href.trim());
                    if !id.is_empty() && !href.is_empty() {
                        let mt = xml_attr(attrs, "media-type")
                            .map(|s| s.trim().to_string())
                            .unwrap_or_default();
                        manifest.insert(id.to_string(), href.to_string());
                        manifest_order.push((href.to_string(), mt));
                    }
                }
            } else if local.eq_ignore_ascii_case("itemref")
                && spine.len() < MAX_EPUB_CHAPTER_COUNT
                && let Some(idref) = xml_attr(attrs, "idref")
                    .map(|v| v.trim().to_string())
                    .filter(|s| !s.is_empty())
            {
                spine.push(idref);
            }
        }
    }

    let mut chapter_paths: Vec<String> = spine
        .iter()
        .filter_map(|idref| manifest.get(idref))
        .map(|href| resolve_epub_path(opf_dir, href))
        .take(MAX_EPUB_CHAPTER_COUNT)
        .collect();

    if chapter_paths.is_empty() {
        chapter_paths = manifest_order
            .into_iter()
            .filter(|(href, media_type)| {
                ["html", "xml"]
                    .iter()
                    .any(|m| find_ascii_case_insensitive(media_type, m).is_some())
                    || [".xhtml", ".html", ".htm"].iter().any(|e| {
                        crate::system::text_util::ends_with_ascii_case_insensitive(href, e)
                    })
            })
            .map(|(href, _)| resolve_epub_path(opf_dir, &href))
            .take(MAX_EPUB_CHAPTER_COUNT)
            .collect();
    }

    Ok((title, chapter_paths))
}

fn resolve_epub_path(base_dir: &str, href: &str) -> String {
    let clean_href = href.split(['?', '#']).next().unwrap_or(href);
    let decoded = url_decode(clean_href).unwrap_or(std::borrow::Cow::Borrowed(clean_href));

    let full = if base_dir.is_empty() {
        decoded.into_owned()
    } else {
        format!("{}/{}", base_dir.trim_end_matches(['/', '\\']), decoded)
    };

    let mut parts: Vec<&str> = Vec::new();
    for part in full.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_post_process_text_and_html_detection() {
        let raw = "Implemen-\ntation done.\n2024 was good. Wait\nDash - keep\n\n";
        let processed = PdfExtractor::post_process_text(raw);
        assert!(processed.contains("Implementation done."));
        assert!(processed.contains("2024 was good. Wait"));
        assert!(processed.contains("Dash - keep"));
        assert_eq!(PdfExtractor::post_process_text("   \n\n "), "");

        let scraper = WebScraper::new().unwrap();
        let md_with_html = "Tutorial mentions <html> and <body> tags.\n# Real Title";
        let (out, _, _) = DocumentLoader::normalize_or_plain_text(
            &scraper,
            "/tmp/guide.md",
            md_with_html.to_string(),
            || "guide".to_string(),
        );
        assert_eq!(out, md_with_html);
    }

    #[test]
    fn test_pdf_bounds_structure_utf16_and_preflight() {
        let pdf_bytes =
            std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/document.pdf")).unwrap();
        let doc = pdf_extract::Document::load_mem(&pdf_bytes).unwrap();
        assert!(
            PdfExtractor::extract_pdf_text_bounded(&doc, 16)
                .unwrap_err()
                .to_string()
                .contains("exceeds maximum allowed size")
        );

        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        std::io::Write::write_all(&mut enc, &vec![b'A'; 64 * 1024]).unwrap();
        let mut bad_adler = enc.finish().unwrap();
        let last = bad_adler.len() - 1;
        bad_adler[last] ^= 0xff;

        // Spoofed /Subtype /Image on a page's /Contents stream must NOT skip preflight
        let mut bypass_doc = pdf_extract::Document::with_version("1.5");
        let mut sdict = pdf_extract::Dictionary::new();
        sdict.set("Subtype", "Image");
        sdict.set("Filter", "FlateDecode");
        let sid = bypass_doc.add_object(pdf_extract::Stream::new(sdict, bad_adler));
        let mut pdict = pdf_extract::Dictionary::new();
        pdict.set("Contents", pdf_extract::Object::Reference(sid));
        bypass_doc.add_object(pdict);
        assert!(PdfExtractor::verify_pdf_stream_budgets(&bypass_doc, 1024).is_err());

        // Chained filters & LZWDecode must be rejected
        let mut chain_doc = pdf_extract::Document::with_version("1.5");
        let mut cdict = pdf_extract::Dictionary::new();
        cdict.set("Filter", vec!["FlateDecode".into(), "FlateDecode".into()]);
        chain_doc.add_object(pdf_extract::Stream::new(cdict, b"x".to_vec()));
        assert!(PdfExtractor::verify_pdf_stream_budgets(&chain_doc, 1024).is_err());

        let mut lzw_doc = pdf_extract::Document::with_version("1.5");
        let mut ldict = pdf_extract::Dictionary::new();
        ldict.set("Filter", "LZWDecode");
        lzw_doc.add_object(pdf_extract::Stream::new(ldict, b"x".to_vec()));
        assert!(PdfExtractor::verify_pdf_stream_budgets(&lzw_doc, 1024).is_err());

        // Malformed PDF missing /Root must return Err instead of panicking in output_doc
        let empty_doc = pdf_extract::Document::with_version("1.5");
        assert!(PdfExtractor::extract_pdf_text_bounded(&empty_doc, 1024).is_err());

        // Raw preflight catches hex-escaped /Obj#53tm + /LZWDecode and /#58Ref + chained filters
        assert!(
            PdfExtractor::preflight_raw_object_streams(
                b"%PDF-1.5\n1 0 obj\n<< /Type /Obj#53tm /Filter /LZWDecode >>\nstream\nabc\nendstream\nendobj"
            )
            .is_err()
        );
        assert!(
            PdfExtractor::preflight_raw_object_streams(
                b"%PDF-1.5\n1 0 obj\n<< /Type /#58Ref /Filter [/ASCII85Decode /FlateDecode] >>\nstream\nabc\nendstream\nendobj"
            )
            .is_err()
        );

        let be_utf16 = [0xFE, 0xFF, 0x00, b'R', 0x00, b'u', 0x00, b's', 0x00, b't'];
        assert_eq!(PdfExtractor::decode_pdf_text_string(&be_utf16), "Rust");
        let le_utf16 = [0xFF, 0xFE, b'O', 0x00, b'K', 0x00];
        assert_eq!(PdfExtractor::decode_pdf_text_string(&le_utf16), "OK");
    }

    #[test]
    fn test_epub_extractor_dedup_lossy_utf8_and_path_resolution() {
        let container_xml = br#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#;
        let opf_xml = br#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>The Great Gatsby</dc:title></metadata><manifest><item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="ch2.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#;
        let ch1 = b"<html><head><title>IgnoredHead</title><style>p{color:red}</style></head><body><h1>Ch1</h1><p>In my younger\xa0years my father gave me advice.</p></body></html>";
        let ch2 = b"<html><body><p>Between West Egg and New York.</p></body></html>";

        let epub_bytes = crate::system::zip::create_test_zip(&[
            ("META-INF/container.xml", &container_xml[..]),
            ("OEBPS/content.opf", &opf_xml[..]),
            ("OEBPS/ch1.xhtml", &ch1[..]),
            ("OEBPS/ch2.xhtml", &ch2[..]),
        ]);

        let scraper = WebScraper::new().unwrap();
        let temp_dir = crate::fs_util::tempdir().unwrap();
        let epub_file = temp_dir.path().join("gatsby.epub");
        std::fs::write(&epub_file, &epub_bytes).unwrap();
        let doc = DocumentLoader::load_file(&epub_file, &scraper).unwrap();
        assert_eq!(doc.title.as_deref(), Some("The Great Gatsby"));
        assert!(doc.url.starts_with("file://"));
        assert_eq!(doc.content.matches("In my younger").count(), 1);
        assert!(doc.content.contains("West Egg"));
        assert!(!doc.content.contains("IgnoredHead"));
        assert!(!doc.content.contains("color:red"));

        assert_eq!(
            resolve_epub_path("OEBPS/text/", "..\\..\\secret%2ffile.xhtml?v=1#top"),
            "secret/file.xhtml"
        );

        // Extensionless EPUB, HTML, and PDF sniffing in DocumentLoader::load_file
        let epub_no_ext = temp_dir.path().join("book_without_ext");
        std::fs::write(&epub_no_ext, &epub_bytes).unwrap();
        let loaded_epub = DocumentLoader::load_file(&epub_no_ext, &scraper).unwrap();
        assert_eq!(loaded_epub.title.as_deref(), Some("The Great Gatsby"));
        assert!(loaded_epub.content.contains("West Egg"));

        let html_no_ext = temp_dir.path().join("article_without_ext");
        std::fs::write(
            &html_no_ext,
            "<!DOCTYPE html><html><head><title>Sniffed HTML</title></head><body><p>Hello extensionless HTML document content.</p></body></html>",
        )
        .unwrap();
        let loaded_html = DocumentLoader::load_file(&html_no_ext, &scraper).unwrap();
        assert_eq!(loaded_html.title.as_deref(), Some("Sniffed HTML"));
        assert!(loaded_html.content.contains("Hello extensionless HTML"));

        let mut mini_pdf = pdf_extract::Document::with_version("1.4");
        let pages_id = mini_pdf.new_object_id();
        let content_id = mini_pdf.add_object(pdf_extract::Stream::new(
            pdf_extract::Dictionary::new(),
            b"BT /F1 12 Tf (Hello synthetic PDF extraction test content here) Tj ET".to_vec(),
        ));
        let mut page_dict = pdf_extract::Dictionary::new();
        page_dict.set("Type", "Page");
        page_dict.set("Parent", pages_id);
        page_dict.set("MediaBox", vec![0.into(), 0.into(), 612.into(), 792.into()]);
        page_dict.set("Contents", content_id);
        let page_id = mini_pdf.add_object(page_dict);
        let mut pages_dict = pdf_extract::Dictionary::new();
        pages_dict.set("Type", "Pages");
        pages_dict.set("Count", 1);
        pages_dict.set("Kids", vec![page_id.into()]);
        mini_pdf.objects.insert(pages_id, pages_dict.into());
        let mut cat_dict = pdf_extract::Dictionary::new();
        cat_dict.set("Type", "Catalog");
        cat_dict.set("Pages", pages_id);
        let cat_id = mini_pdf.add_object(cat_dict);
        mini_pdf.trailer.set("Root", cat_id);

        // Missing /Font resource referenced by Tf must fail cleanly instead of panicking in pdf_extract
        assert!(PdfExtractor::extract_pdf_text_bounded(&mini_pdf, 4096).is_err());

        let mut f1 = pdf_extract::Dictionary::new();
        f1.set("Type", "Font");
        f1.set("Subtype", "Type1");
        f1.set("BaseFont", "Helvetica");
        let mut fonts = pdf_extract::Dictionary::new();
        fonts.set("F1", f1);
        let mut res = pdf_extract::Dictionary::new();
        res.set("Font", fonts);
        if let Some(pdf_extract::Object::Dictionary(pd)) = mini_pdf.objects.get_mut(&page_id) {
            pd.set("Resources", res);
        }
        let mut mini_bytes = Vec::new();
        mini_pdf.save_to(&mut mini_bytes).unwrap();
        let pdf_no_ext = temp_dir.path().join("paper_without_ext");
        std::fs::write(&pdf_no_ext, &mini_bytes).unwrap();
        let loaded_pdf = DocumentLoader::load_file(&pdf_no_ext, &scraper).unwrap();
        assert!(loaded_pdf.content.contains("Hello synthetic PDF"));
    }
}
