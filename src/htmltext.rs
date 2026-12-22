//! Minimal, dependency-free HTML → readable plain text conversion.
//!
//! Email bodies are untrusted HTML. Instead of rendering them (which would allow
//! remote tracking pixels, scripts, CSS tricks, ...), we reduce them to plain
//! text that egui can display safely. Block elements become line breaks, table
//! cells are separated by two spaces, links keep their text (or their URL when
//! the link has no text), and `script`/`style`/`head`/... are dropped entirely.

const MAX_OUTPUT_CHARS: usize = 200_000;

/// Convert an HTML fragment or document into readable plain text.
pub fn html_to_text(html: &str) -> String {
    let mut builder = Builder::new();
    let len = html.len();
    let mut i = 0usize;
    let mut pre_depth: usize = 0;
    let mut link_stack: Vec<LinkFrame> = Vec::new();

    while i < len && !builder.truncated {
        let next_lt = match html[i..].find('<') {
            Some(offset) => i + offset,
            None => len,
        };

        if next_lt > i {
            let segment = &html[i..next_lt];
            handle_text(
                &mut builder,
                segment,
                pre_depth > 0,
                link_stack.last_mut(),
            );
            i = next_lt;
            if i >= len {
                break;
            }
        }

        let rest = &html[i..];
        if rest.starts_with("<!--") {
            match rest.find("-->") {
                Some(offset) => i += offset + 3,
                None => break,
            }
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            match rest.find('>') {
                Some(offset) => i += offset + 1,
                None => break,
            }
            continue;
        }

        let Some((inner, consumed)) = parse_tag(rest) else {
            // A stray '<' that does not start a tag: keep it as text.
            handle_text(&mut builder, "<", pre_depth > 0, link_stack.last_mut());
            i += 1;
            continue;
        };
        i += consumed;

        let trimmed = inner.trim();
        let closing = trimmed.starts_with('/');
        let after_slash = if closing { &trimmed[1..] } else { trimmed };
        let name_len = after_slash
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b':' | b'_'))
            .count();
        let name = after_slash[..name_len].to_ascii_lowercase();
        let attrs = &after_slash[name_len..];

        // Raw-text / non-content elements: skip everything up to the matching close tag.
        if !closing
            && matches!(
                name.as_str(),
                "script" | "style" | "head" | "title" | "svg" | "noscript" | "template" | "xml"
            )
        {
            let close_pat = format!("</{name}");
            if let Some(rel) = find_ascii_case_insensitive(&html[i..], &close_pat) {
                let close_start = i + rel;
                match html[close_start..].find('>') {
                    Some(offset) => i = close_start + offset + 1,
                    None => i = len,
                }
            } else {
                i = len;
            }
            continue;
        }

        let opening = !closing;
        match name.as_str() {
            "br" => {
                if opening {
                    builder.break_line(1);
                }
            }
            "hr" => builder.break_line(2),
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "table" | "ul"
            | "ol" | "dl" | "section" | "article" | "header" | "footer" | "main" | "aside"
            | "figure" | "figcaption" | "address" | "fieldset" | "form" => {
                builder.break_line(2);
            }
            "div" | "tr" | "dt" | "dd" | "center" | "tbody" | "thead" | "tfoot" | "caption" => {
                builder.break_line(1);
            }
            "li" => {
                if opening {
                    builder.break_line(1);
                    builder.push_raw("• ");
                } else {
                    builder.break_line(1);
                }
            }
            "td" | "th" => builder.cell_separator(),
            "pre" => {
                if opening {
                    pre_depth += 1;
                } else {
                    pre_depth = pre_depth.saturating_sub(1);
                }
                builder.break_line(2);
            }
            "a" if opening => {
                let href = extract_attr(attrs, "href")
                    .map(|value| decode_entities(&value).trim().to_string())
                    .unwrap_or_default();
                link_stack.push(LinkFrame {
                    href,
                    text: String::new(),
                });
            }
            "a" => {
                if let Some(frame) = link_stack.pop() {
                    if frame.text.trim().is_empty() && is_http_url(&frame.href) {
                        builder.push_str(frame.href.trim());
                    }
                }
            }
            _ => {}
        }
    }

    // Any links left open (malformed HTML): emit their URL if they had no text.
    while let Some(frame) = link_stack.pop() {
        if frame.text.trim().is_empty() && is_http_url(&frame.href) {
            builder.push_str(frame.href.trim());
        }
    }

    builder.finish()
}

struct LinkFrame {
    href: String,
    text: String,
}

fn is_http_url(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn handle_text(builder: &mut Builder, segment: &str, pre: bool, link: Option<&mut LinkFrame>) {
    let decoded = decode_entities(segment);
    if let Some(frame) = link {
        frame.text.push_str(&decoded);
    }
    if pre {
        let normalized = decoded.replace("\r\n", "\n").replace('\r', "\n");
        builder.push_raw(&normalized);
    } else {
        for ch in decoded.chars() {
            if matches!(ch, '\u{200B}' | '\u{FEFF}' | '\u{00AD}') {
                continue;
            }
            if ch.is_whitespace() {
                builder.pending_space = builder.pending_space.max(1);
            } else {
                builder.push_char(ch);
            }
        }
    }
}

/// Parse a tag starting at `input[0] == '<'`.
/// Returns the tag's inner text (without `<` and `>`) and the number of bytes consumed.
fn parse_tag(input: &str) -> Option<(&str, usize)> {
    let bytes = input.as_bytes();
    debug_assert_eq!(bytes.first(), Some(&b'<'));
    // A tag name must start right after '<' (or '</'); otherwise '<' is plain text.
    let first = *bytes.get(1)?;
    let valid_start = first.is_ascii_alphabetic()
        || (first == b'/' && bytes.get(2).is_some_and(u8::is_ascii_alphabetic));
    if !valid_start {
        return None;
    }
    let mut j = 1usize;
    let mut quote: Option<u8> = None;
    while j < bytes.len() {
        let b = bytes[j];
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => {
                if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'>' {
                    return Some((&input[1..j], j + 1));
                } else if b == b'<' {
                    // Another '<' before '>': the first one was not a real tag.
                    return None;
                }
            }
        }
        j += 1;
    }
    None
}

/// Find the value of an attribute inside the attribute part of a tag.
fn extract_attr(attrs: &str, attr_name: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    while i < len {
        // Skip whitespace and stray slashes.
        while i < len && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let name_start = i;
        while i < len
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'=' | b'/' | b'>')
        {
            i += 1;
        }
        let name = &attrs[name_start..i];
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value: Option<&str> = None;
        if i < len && bytes[i] == b'=' {
            i += 1;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < len && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let value_start = i;
                while i < len && bytes[i] != quote {
                    i += 1;
                }
                value = Some(&attrs[value_start..i]);
                if i < len {
                    i += 1;
                }
            } else {
                let value_start = i;
                while i < len && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                value = Some(&attrs[value_start..i]);
            }
        }
        if !name.is_empty() && name.eq_ignore_ascii_case(attr_name) {
            return value.map(|v| v.to_string());
        }
        if name.is_empty() && value.is_none() {
            // No progress possible; avoid an infinite loop.
            i += 1;
        }
    }
    None
}

fn find_ascii_case_insensitive(haystack: &str, needle_lower: &str) -> Option<usize> {
    let lower = haystack.to_ascii_lowercase();
    lower.find(needle_lower)
}

struct Builder {
    out: String,
    pending_breaks: usize,
    pending_space: usize,
    truncated: bool,
}

impl Builder {
    fn new() -> Self {
        Self {
            out: String::new(),
            pending_breaks: 0,
            pending_space: 0,
            truncated: false,
        }
    }

    fn break_line(&mut self, count: usize) {
        self.pending_space = 0;
        self.pending_breaks = self.pending_breaks.max(count);
    }

    fn cell_separator(&mut self) {
        if !self.out.is_empty() && self.pending_breaks == 0 {
            self.pending_space = self.pending_space.max(2);
        }
    }

    fn flush_pending(&mut self) {
        if self.out.is_empty() {
            self.pending_breaks = 0;
            self.pending_space = 0;
            return;
        }
        if self.pending_breaks > 0 {
            for _ in 0..self.pending_breaks {
                self.out.push('\n');
            }
            self.pending_breaks = 0;
            self.pending_space = 0;
        } else if self.pending_space > 0 {
            if !self.out.ends_with('\n') && !self.out.ends_with(' ') {
                for _ in 0..self.pending_space {
                    self.out.push(' ');
                }
            }
            self.pending_space = 0;
        }
    }

    fn push_char(&mut self, ch: char) {
        if self.out.len() >= MAX_OUTPUT_CHARS {
            self.truncated = true;
            return;
        }
        self.flush_pending();
        self.out.push(ch);
    }

    fn push_str(&mut self, text: &str) {
        for ch in text.chars() {
            self.push_char(ch);
        }
    }

    /// Append text verbatim (used for `<pre>` content and bullets).
    fn push_raw(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.flush_pending();
        let remaining = MAX_OUTPUT_CHARS.saturating_sub(self.out.len());
        if text.len() > remaining {
            let mut end = remaining;
            while end > 0 && !text.is_char_boundary(end) {
                end -= 1;
            }
            self.out.push_str(&text[..end]);
            self.truncated = true;
        } else {
            self.out.push_str(text);
        }
    }

    fn finish(self) -> String {
        let mut result = String::with_capacity(self.out.len());
        let mut blank_run = 0usize;
        for line in self.out.lines() {
            let line = line.trim_end();
            if line.trim().is_empty() {
                blank_run += 1;
                if blank_run > 1 || result.is_empty() {
                    continue;
                }
                result.push('\n');
            } else {
                blank_run = 0;
                result.push_str(line);
                result.push('\n');
            }
        }
        while result.ends_with('\n') {
            result.pop();
        }
        result
    }
}

/// Decode common HTML character references (named and numeric).
pub fn decode_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'&' {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i] != b'&' {
                i += 1;
            }
            out.push_str(&input[start..i]);
            continue;
        }
        // Find the terminating ';' within a reasonable distance.
        let mut semi = None;
        let mut j = i + 1;
        while j < bytes.len() && j <= i + 12 {
            let b = bytes[j];
            if b == b';' {
                semi = Some(j);
                break;
            }
            if !(b.is_ascii_alphanumeric() || b == b'#') {
                break;
            }
            j += 1;
        }
        let Some(semi) = semi else {
            out.push('&');
            i += 1;
            continue;
        };
        let entity = &input[i + 1..semi];
        match decode_entity(entity) {
            Some(decoded) => {
                out.push_str(&decoded);
                i = semi + 1;
            }
            None => {
                out.push('&');
                i += 1;
            }
        }
    }
    out
}

fn decode_entity(entity: &str) -> Option<String> {
    if let Some(number) = entity.strip_prefix('#') {
        let value = if let Some(hex) = number.strip_prefix(['x', 'X']) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            number.parse::<u32>().ok()?
        };
        // Drop invisible / formatting code points so obfuscated text reassembles.
        if matches!(value, 0x00AD | 0x200B | 0x200C | 0x200D | 0x2060 | 0xFEFF | 0xFE0E | 0xFE0F) {
            return Some(String::new());
        }
        if value == 0x00A0 || value == 0x2007 || value == 0x202F {
            return Some(" ".to_string());
        }
        if value < 0x20 && !matches!(value, 0x09 | 0x0A | 0x0D) {
            return Some(String::new());
        }
        if (0x7F..=0x9F).contains(&value) {
            return Some(String::new());
        }
        return char::from_u32(value).map(|c| c.to_string());
    }

    let ch = match entity {
        "amp" | "AMP" => '&',
        "lt" | "LT" => '<',
        "gt" | "GT" => '>',
        "quot" | "QUOT" => '"',
        "apos" => '\'',
        "nbsp" | "ensp" | "emsp" | "thinsp" | "hairsp" => ' ',
        "zwnj" | "zwj" | "shy" | "lrm" | "rlm" => return Some(String::new()),
        "copy" | "COPY" => '©',
        "reg" | "REG" => '®',
        "trade" => '™',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "laquo" => '«',
        "raquo" => '»',
        "bull" | "bullet" => '•',
        "middot" => '·',
        "times" => '×',
        "divide" => '÷',
        "euro" => '€',
        "pound" => '£',
        "yen" => '¥',
        "cent" => '¢',
        "sect" => '§',
        "deg" => '°',
        "plusmn" => '±',
        "frac12" => '½',
        "frac14" => '¼',
        "frac34" => '¾',
        "sup1" => '¹',
        "sup2" => '²',
        "sup3" => '³',
        "rarr" => '→',
        "larr" => '←',
        "uarr" => '↑',
        "darr" => '↓',
        "harr" => '↔',
        "brvbar" => '¦',
        "uml" => '¨',
        "macr" => '¯',
        "acute" => '´',
        "cedil" => '¸',
        "ordf" => 'ª',
        "ordm" => 'º',
        "iexcl" => '¡',
        "iquest" => '¿',
        "szlig" => 'ß',
        "agrave" => 'à',
        "aacute" => 'á',
        "acirc" => 'â',
        "atilde" => 'ã',
        "auml" => 'ä',
        "aring" => 'å',
        "aelig" => 'æ',
        "ccedil" => 'ç',
        "egrave" => 'è',
        "eacute" => 'é',
        "ecirc" => 'ê',
        "euml" => 'ë',
        "igrave" => 'ì',
        "iacute" => 'í',
        "icirc" => 'î',
        "iuml" => 'ï',
        "ntilde" => 'ñ',
        "ograve" => 'ò',
        "oacute" => 'ó',
        "ocirc" => 'ô',
        "otilde" => 'õ',
        "ouml" => 'ö',
        "oslash" => 'ø',
        "ugrave" => 'ù',
        "uacute" => 'ú',
        "ucirc" => 'û',
        "uuml" => 'ü',
        "yacute" => 'ý',
        "yuml" => 'ÿ',
        _ => return None,
    };
    Some(ch.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_passthrough() {
        assert_eq!(html_to_text("Hello world"), "Hello world");
    }

    #[test]
    fn paragraphs_and_breaks() {
        let html = "<p>Hello <b>world</b></p><p>Second<br>line</p>";
        assert_eq!(html_to_text(html), "Hello world\n\nSecond\nline");
    }

    #[test]
    fn skips_script_style_head() {
        let html = r#"<html><head><title>Secret title</title><style>p{color:red}</style></head>
            <body><script>alert('x')</script><p>Visible text</p><!-- hidden comment --></body></html>"#;
        assert_eq!(html_to_text(html), "Visible text");
    }

    #[test]
    fn decodes_entities() {
        assert_eq!(
            decode_entities("Tom &amp; Jerry &lt;3 &quot;hi&quot; &#39;x&#39; &#x4e2d;&#25991; &nbsp;ok &unknown;"),
            "Tom & Jerry <3 \"hi\" 'x' 中文  ok &unknown;"
        );
    }

    #[test]
    fn zero_width_entities_are_dropped() {
        let html = "<p>Code: 12&#8203;34&#x200B;56</p>";
        assert_eq!(html_to_text(html), "Code: 123456");
    }

    #[test]
    fn links_keep_text_or_url() {
        let html = r#"<p>Click <a href="https://example.com/verify?t=1&amp;u=2">Verify now</a></p>
            <p><a href="https://example.com/button"><img src="btn.png"></a></p>
            <p><a href="javascript:alert(1)"></a></p>"#;
        let text = html_to_text(html);
        assert!(text.contains("Click Verify now"));
        assert!(text.contains("https://example.com/button"));
        assert!(!text.contains("javascript:"));
    }

    #[test]
    fn table_cells_are_separated() {
        let html = "<table><tr><td>Label</td><td>123456</td></tr><tr><td>A</td><td>B</td></tr></table>";
        let text = html_to_text(html);
        assert_eq!(text, "Label  123456\nA  B");
    }

    #[test]
    fn list_items_get_bullets() {
        let html = "<ul><li>One</li><li>Two</li></ul>";
        assert_eq!(html_to_text(html), "• One\n• Two");
    }

    #[test]
    fn collapses_whitespace_and_blank_lines() {
        let html = "<div>  a   b  </div>\n\n\n<div>   </div><div>c</div>";
        assert_eq!(html_to_text(html), "a b\nc");
    }

    #[test]
    fn preserves_chinese_text() {
        let html = "<div><p>尊敬的用户：</p><p>您的验证码为 <strong>482913</strong>，5 分钟内有效。</p></div>";
        assert_eq!(
            html_to_text(html),
            "尊敬的用户：\n\n您的验证码为 482913，5 分钟内有效。"
        );
    }

    #[test]
    fn pre_block_keeps_whitespace() {
        let html = "<pre>line 1\n    indented</pre>";
        assert_eq!(html_to_text(html), "line 1\n    indented");
    }

    #[test]
    fn stray_less_than_is_text() {
        assert_eq!(html_to_text("a < b and c > d"), "a < b and c > d");
    }

    #[test]
    fn quoted_attribute_with_gt() {
        let html = r#"<a href="https://example.com/?a=1>2" title="x>y">Link</a>"#;
        assert_eq!(html_to_text(html), "Link");
    }
}
