use anyhow::{Context, Result, bail};
use std::ops::Range;

pub const OPTION: &str = "caps:latn_switch";
const CAPS_KEY: &str = r#"(modifiers:[],key:"Caps_Lock")"#;

#[derive(Debug)]
struct Entry {
    span: Range<usize>,
    key: Range<usize>,
    value: Range<usize>,
}

#[derive(Debug)]
struct Container {
    entries: Vec<Entry>,
    close: usize,
}

fn skip_trivia(s: &[u8], mut i: usize) -> usize {
    loop {
        while i < s.len() && s[i].is_ascii_whitespace() {
            i += 1;
        }
        if s[i..].starts_with(b"//") {
            while i < s.len() && s[i] != b'\n' {
                i += 1;
            }
        } else if s[i..].starts_with(b"/*") {
            match s[i + 2..].windows(2).position(|w| w == b"*/") {
                Some(p) => i += p + 4,
                None => return s.len(),
            }
        } else {
            return i;
        }
    }
}

fn skip_string(s: &[u8], mut i: usize) -> Result<usize> {
    i += 1;
    while i < s.len() {
        match s[i] {
            b'\\' => i += 2,
            b'"' => return Ok(i + 1),
            _ => i += 1,
        }
    }
    bail!("unterminated string")
}

fn scan_until(s: &[u8], mut i: usize, stops: &[u8]) -> Result<usize> {
    let mut depth = 0usize;
    while i < s.len() {
        let c = s[i];
        if c == b'"' {
            i = skip_string(s, i)?;
            continue;
        }
        if depth == 0 && (stops.contains(&c) || matches!(c, b')' | b']' | b'}')) {
            return Ok(i);
        }
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    bail!("unexpected end of input")
}

fn parse_container(text: &str, open: u8, close: u8) -> Result<Container> {
    let s = text.as_bytes();
    let mut i = skip_trivia(s, 0);
    if s.get(i) != Some(&open) {
        bail!("expected '{}' at offset {i}", open as char);
    }
    i += 1;
    let mut entries = Vec::new();
    loop {
        i = skip_trivia(s, i);
        match s.get(i) {
            None => bail!("missing '{}'", close as char),
            Some(c) if *c == close => break,
            _ => {}
        }
        let start = i;
        let key_end = scan_until(s, i, b":")?;
        if s.get(key_end) != Some(&b':') {
            bail!("expected ':' at offset {key_end}");
        }
        let value_start = skip_trivia(s, key_end + 1);
        let value_end = scan_until(s, value_start, b",")?;
        let mut end = value_end;
        if s.get(end) == Some(&b',') {
            end += 1;
        }
        entries.push(Entry {
            span: start..end,
            key: start..trim_end(s, key_end),
            value: value_start..trim_end(s, value_end),
        });
        if s.get(value_end) != Some(&b',') {
            i = skip_trivia(s, value_end);
            if s.get(i) != Some(&close) {
                bail!("expected ',' or '{}' at offset {i}", close as char);
            }
            break;
        }
        i = end;
    }
    if !text[i + 1..].trim().is_empty() {
        bail!("unexpected text after '{}'", close as char);
    }
    Ok(Container { entries, close: i })
}

fn trim_end(s: &[u8], mut end: usize) -> usize {
    while end > 0 && s[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    end
}

fn canonical(text: &str) -> String {
    let mut out = String::new();
    let mut in_string = false;
    let mut escaped = false;
    for c in text.chars() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if !c.is_whitespace() {
            out.push(c);
        }
    }
    out.replace(",)", ")").replace(",]", "]")
}

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn unquote(text: &str) -> Result<String> {
    let inner = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .with_context(|| format!("expected a string, found {text}"))?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => bail!("dangling escape in {text}"),
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

pub fn spawn_value(command: &str) -> String {
    format!("Spawn({})", quote(command))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Unchanged,
    Changed(String),
}

pub fn add_shortcut(text: Option<&str>, command: &str) -> Result<Change> {
    let value = spawn_value(command);
    let entry =
        format!("    (\n        modifiers: [],\n        key: \"Caps_Lock\",\n    ): {value},\n");
    let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
        return Ok(Change::Changed(format!("{{\n{entry}}}")));
    };
    let map = parse_container(text, b'{', b'}').context("cannot parse custom shortcuts")?;
    for e in &map.entries {
        if canonical(&text[e.key.clone()]) == CAPS_KEY {
            if canonical(&text[e.value.clone()]) == canonical(&value) {
                return Ok(Change::Unchanged);
            }
            bail!(
                "Caps Lock already has a custom shortcut: {}",
                &text[e.value.clone()]
            );
        }
    }
    let mut out = String::new();
    match map.entries.last() {
        Some(last) => {
            out.push_str(&text[..last.span.end]);
            if !text[..last.span.end].ends_with(',') {
                out.push(',');
            }
            out.push('\n');
        }
        None => out.push_str("{\n"),
    }
    out.push_str(&entry);
    out.push_str(&text[map.close..]);
    parse_container(&out, b'{', b'}').context("edited shortcuts do not parse")?;
    Ok(Change::Changed(out))
}

pub fn remove_shortcut(text: &str, marker: &str) -> Result<Change> {
    let map = parse_container(text, b'{', b'}').context("cannot parse custom shortcuts")?;
    let Some(e) = map.entries.iter().find(|e| {
        canonical(&text[e.key.clone()]) == CAPS_KEY && text[e.value.clone()].contains(marker)
    }) else {
        return Ok(Change::Unchanged);
    };
    let mut start = e.span.start;
    while start > 0 && matches!(text.as_bytes()[start - 1], b' ' | b'\t') {
        start -= 1;
    }
    let mut end = e.span.end;
    if text.as_bytes().get(end) == Some(&b'\n') {
        end += 1;
    }
    let out = format!("{}{}", &text[..start], &text[end..]);
    parse_container(&out, b'{', b'}').context("edited shortcuts do not parse")?;
    Ok(Change::Changed(out))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct XkbNames {
    pub rules: String,
    pub model: String,
    pub layout: String,
    pub variant: String,
    pub options: Option<String>,
}

fn options_value(text: &str) -> Result<Option<String>> {
    let t = text.trim();
    if t == "None" {
        return Ok(None);
    }
    let inner = t
        .strip_prefix("Some(")
        .and_then(|t| t.strip_suffix(')'))
        .with_context(|| format!("unexpected options value {t}"))?;
    Ok(Some(unquote(inner.trim())?))
}

pub fn read_xkb(text: &str) -> Result<XkbNames> {
    let st = parse_container(text, b'(', b')').context("cannot parse xkb_config")?;
    let mut names = XkbNames::default();
    for e in &st.entries {
        let value = &text[e.value.clone()];
        match text[e.key.clone()].trim() {
            "rules" => names.rules = unquote(value)?,
            "model" => names.model = unquote(value)?,
            "layout" => names.layout = unquote(value)?,
            "variant" => names.variant = unquote(value)?,
            "options" => names.options = options_value(value)?,
            _ => {}
        }
    }
    Ok(names)
}

pub fn with_option(options: Option<&str>) -> Result<String> {
    let current = options.unwrap_or("");
    let items: Vec<&str> = current.split(',').map(str::trim).collect();
    if let Some(other) = items
        .iter()
        .find(|o| o.starts_with("caps:") && **o != OPTION)
    {
        bail!("XKB option {other} already changes Caps Lock; remove it first");
    }
    if items.contains(&OPTION) {
        return Ok(current.to_owned());
    }
    Ok(if current.is_empty() {
        OPTION.to_owned()
    } else {
        format!("{current},{OPTION}")
    })
}

fn without_option(options: &str) -> Option<String> {
    let kept: Vec<&str> = options.split(',').filter(|o| o.trim() != OPTION).collect();
    let joined = kept.join(",");
    (!joined.is_empty()).then_some(joined)
}

fn set_options(text: &str, options: Option<&str>) -> Result<String> {
    let st = parse_container(text, b'(', b')').context("cannot parse xkb_config")?;
    let value = match options {
        Some(o) => format!("Some({})", quote(o)),
        None => "None".to_owned(),
    };
    let out = match st
        .entries
        .iter()
        .find(|e| text[e.key.clone()].trim() == "options")
    {
        Some(e) => format!("{}{value}{}", &text[..e.value.start], &text[e.value.end..]),
        None => {
            let (insert_at, sep) = match st.entries.last() {
                Some(l) if text[..l.span.end].ends_with(',') => (l.span.end, ""),
                Some(l) => (l.span.end, ","),
                None => (text.find('(').map_or(0, |p| p + 1), ""),
            };
            format!(
                "{}{sep}\n    options: {value},\n{}",
                &text[..insert_at],
                &text[st.close..]
            )
        }
    };
    read_xkb(&out).context("edited xkb_config does not parse")?;
    Ok(out)
}

pub fn add_option(text: &str) -> Result<Change> {
    let names = read_xkb(text)?;
    let options = with_option(names.options.as_deref())?;
    if names.options.as_deref() == Some(options.as_str()) {
        return Ok(Change::Unchanged);
    }
    Ok(Change::Changed(set_options(text, Some(&options))?))
}

pub fn remove_option(text: &str) -> Result<Change> {
    let names = read_xkb(text)?;
    let Some(current) = names.options.as_deref() else {
        return Ok(Change::Unchanged);
    };
    if !current.split(',').any(|o| o.trim() == OPTION) {
        return Ok(Change::Unchanged);
    }
    Ok(Change::Changed(set_options(
        text,
        without_option(current).as_deref(),
    )?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORTCUTS: &str = r#"{
    (
        modifiers: [
            Shift,
        ],
        key: "Caps_Lock",
    ): Disable,
    (
        modifiers: [
            Super,
        ],
        key: "space",
    ): System(InputSourceSwitch),
}"#;

    const XKB: &str = r#"(
    rules: "",
    model: "pc105",
    layout: "se,by,ru",
    variant: "us,,",
    options: Some(",lv3:ralt_switch,compose:rctrl"),
    repeat_delay: 600,
    repeat_rate: 25,
)"#;

    const CMD: &str = "/home/u/.local/bin/cosmic-latn-caps toggle";

    fn changed(c: Change) -> String {
        match c {
            Change::Changed(s) => s,
            Change::Unchanged => panic!("expected a change"),
        }
    }

    #[test]
    fn adds_and_removes_shortcut() {
        let added = changed(add_shortcut(Some(SHORTCUTS), CMD).unwrap());
        assert!(added.ends_with(&format!(
            "    (\n        modifiers: [],\n        key: \"Caps_Lock\",\n    ): Spawn(\"{CMD}\"),\n}}"
        )));
        assert_eq!(add_shortcut(Some(&added), CMD).unwrap(), Change::Unchanged);
        let removed = changed(remove_shortcut(&added, "cosmic-latn-caps").unwrap());
        assert_eq!(removed, SHORTCUTS);
    }

    #[test]
    fn adds_shortcut_to_empty_or_missing_file() {
        let fresh = changed(add_shortcut(None, CMD).unwrap());
        parse_container(&fresh, b'{', b'}').unwrap();
        let from_empty = changed(add_shortcut(Some("{}"), CMD).unwrap());
        assert_eq!(fresh, from_empty);
        let compact =
            changed(add_shortcut(Some("{(modifiers:[Super],key:\"a\"):Disable}"), CMD).unwrap());
        assert!(compact.starts_with("{(modifiers:[Super],key:\"a\"):Disable,\n    ("));
    }

    #[test]
    fn refuses_foreign_caps_shortcut() {
        let text = "{\n    (modifiers: [], key: \"Caps_Lock\"): Spawn(\"other\"),\n}";
        assert!(add_shortcut(Some(text), CMD).is_err());
        assert_eq!(
            remove_shortcut(text, "cosmic-latn-caps").unwrap(),
            Change::Unchanged
        );
    }

    #[test]
    fn reads_xkb_names() {
        let n = read_xkb(XKB).unwrap();
        assert_eq!(n.layout, "se,by,ru");
        assert_eq!(n.variant, "us,,");
        assert_eq!(n.options.as_deref(), Some(",lv3:ralt_switch,compose:rctrl"));
    }

    #[test]
    fn adds_and_removes_option() {
        let added = changed(add_option(XKB).unwrap());
        assert!(added.contains(
            "options: Some(\",lv3:ralt_switch,compose:rctrl,caps:latn_switch\"),\n    repeat_delay"
        ));
        assert_eq!(add_option(&added).unwrap(), Change::Unchanged);
        assert_eq!(changed(remove_option(&added).unwrap()), XKB);
        assert_eq!(remove_option(XKB).unwrap(), Change::Unchanged);
    }

    #[test]
    fn option_from_none_and_back() {
        let text = XKB.replace("Some(\",lv3:ralt_switch,compose:rctrl\")", "None");
        let added = changed(add_option(&text).unwrap());
        assert!(added.contains("options: Some(\"caps:latn_switch\"),"));
        assert_eq!(changed(remove_option(&added).unwrap()), text);
    }

    #[test]
    fn option_field_missing() {
        let text = "(\n    layout: \"us,ru\",\n)";
        let added = changed(add_option(text).unwrap());
        assert_eq!(read_xkb(&added).unwrap().options.as_deref(), Some(OPTION));
    }

    #[test]
    fn refuses_conflicting_caps_option() {
        let text = XKB.replace("compose:rctrl", "caps:escape");
        assert!(add_option(&text).is_err());
    }
}
