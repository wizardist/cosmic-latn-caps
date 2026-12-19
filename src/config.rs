use anyhow::{Context, Result, bail};

pub const OPTION: &str = "caps:latn_switch";
const CAPS_KEY: &str = "    (\n        modifiers: [],\n        key: \"Caps_Lock\",\n    ): ";

fn shortcut_entry(command: &str) -> String {
    format!("{CAPS_KEY}Spawn({command:?}),\n")
}

/// Returns the new text, or None if the shortcut is already there.
pub fn add_shortcut(text: Option<&str>, command: &str) -> Result<Option<String>> {
    let entry = shortcut_entry(command);
    let text = text.map(str::trim_end).filter(|t| !t.is_empty());
    let text = text.unwrap_or("{}");
    if text.contains(&entry) {
        return Ok(None);
    }
    if text.contains(CAPS_KEY) {
        bail!("Caps Lock already has a custom shortcut");
    }
    let body = text
        .strip_suffix('}')
        .context("custom shortcuts do not end with '}'")?;
    let newline = if body.ends_with('\n') { "" } else { "\n" };
    Ok(Some(format!("{body}{newline}{entry}}}")))
}

pub fn remove_shortcut(text: &str, command: &str) -> Option<String> {
    let entry = shortcut_entry(command);
    text.contains(&entry).then(|| text.replacen(&entry, "", 1))
}

fn edit_options(text: &str, edit: impl FnOnce(&str) -> Result<String>) -> Result<Option<String>> {
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    let line = lines
        .iter_mut()
        .find(|l| l.trim_start().starts_with("options:"))
        .context("xkb_config has no options field")?;
    let value = line.trim_start()["options:".len()..]
        .trim()
        .trim_end_matches(',');
    let current = match value {
        "None" => "",
        _ => value
            .strip_prefix("Some(\"")
            .and_then(|v| v.strip_suffix("\")"))
            .with_context(|| format!("unexpected options value {value}"))?,
    };
    let new = edit(current)?;
    if new == current {
        return Ok(None);
    }
    *line = match new.as_str() {
        "" => "    options: None,".to_owned(),
        _ => format!("    options: Some(\"{new}\"),"),
    };
    Ok(Some(lines.join("\n")))
}

/// Returns the new text, or None if the option is already there.
pub fn add_option(text: &str) -> Result<Option<String>> {
    edit_options(text, |current| {
        let items: Vec<&str> = current.split(',').map(str::trim).collect();
        if let Some(other) = items
            .iter()
            .find(|o| o.starts_with("caps:") && **o != OPTION)
        {
            bail!("XKB option {other} already changes Caps Lock; remove it first");
        }
        Ok(match current {
            _ if items.contains(&OPTION) => current.to_owned(),
            "" => OPTION.to_owned(),
            _ => format!("{current},{OPTION}"),
        })
    })
}

/// Returns the new text, or None if the option is not there.
pub fn remove_option(text: &str) -> Result<Option<String>> {
    edit_options(text, |current| {
        let kept: Vec<&str> = current.split(',').filter(|o| o.trim() != OPTION).collect();
        Ok(kept.join(","))
    })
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

    #[test]
    fn adds_and_removes_shortcut() {
        let added = add_shortcut(Some(SHORTCUTS), CMD).unwrap().unwrap();
        assert!(added.ends_with(&format!(
            "    (\n        modifiers: [],\n        key: \"Caps_Lock\",\n    ): Spawn(\"{CMD}\"),\n}}"
        )));
        assert_eq!(add_shortcut(Some(&added), CMD).unwrap(), None);
        assert_eq!(remove_shortcut(&added, CMD).unwrap(), SHORTCUTS);
        assert_eq!(remove_shortcut(SHORTCUTS, CMD), None);
    }

    #[test]
    fn adds_shortcut_to_empty_or_missing_file() {
        let fresh = add_shortcut(None, CMD).unwrap().unwrap();
        assert_eq!(fresh, format!("{{\n{}}}", shortcut_entry(CMD)));
        assert_eq!(add_shortcut(Some("{}"), CMD).unwrap().unwrap(), fresh);
    }

    #[test]
    fn refuses_foreign_caps_shortcut() {
        let text = format!("{{\n{CAPS_KEY}Spawn(\"other\"),\n}}");
        assert!(add_shortcut(Some(&text), CMD).is_err());
    }

    #[test]
    fn adds_and_removes_option() {
        let added = add_option(XKB).unwrap().unwrap();
        assert!(added.contains(
            "options: Some(\",lv3:ralt_switch,compose:rctrl,caps:latn_switch\"),\n    repeat_delay"
        ));
        assert_eq!(add_option(&added).unwrap(), None);
        assert_eq!(remove_option(&added).unwrap().unwrap(), XKB);
        assert_eq!(remove_option(XKB).unwrap(), None);
    }

    #[test]
    fn option_from_none_and_back() {
        let text = XKB.replace("Some(\",lv3:ralt_switch,compose:rctrl\")", "None");
        let added = add_option(&text).unwrap().unwrap();
        assert!(added.contains("options: Some(\"caps:latn_switch\"),"));
        assert_eq!(remove_option(&added).unwrap().unwrap(), text);
    }

    #[test]
    fn refuses_conflicting_caps_option() {
        let text = XKB.replace("compose:rctrl", "caps:escape");
        assert!(add_option(&text).is_err());
    }
}
