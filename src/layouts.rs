use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Latin,
    NonLatin,
}

impl Script {
    fn index(self) -> usize {
        match self {
            Script::Latin => 0,
            Script::NonLatin => 1,
        }
    }

    fn opposite(self) -> Script {
        match self {
            Script::Latin => Script::NonLatin,
            Script::NonLatin => Script::Latin,
        }
    }
}

impl fmt::Display for Script {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Script::Latin => "Latin",
            Script::NonLatin => "non-Latin",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub name: String,
    pub script: Script,
}

const LETTER_KEYS: [&str; 26] = [
    "AD01", "AD02", "AD03", "AD04", "AD05", "AD06", "AD07", "AD08", "AD09", "AD10", "AC01", "AC02",
    "AC03", "AC04", "AC05", "AC06", "AC07", "AC08", "AC09", "AB01", "AB02", "AB03", "AB04", "AB05",
    "AB06", "AB07",
];

const NON_LATIN_PREFIXES: [&str; 17] = [
    "Cyrillic_",
    "Ukrainian_",
    "Byelorussian_",
    "Serbian_",
    "Macedonia_",
    "Greek_",
    "hebrew_",
    "Arabic_",
    "arabic_",
    "Farsi_",
    "Thai_",
    "Armenian_",
    "Georgian_",
    "kana_",
    "Hangul",
    "Sinh_",
    "braille_",
];

fn is_latin_codepoint(cp: u32) -> bool {
    matches!(cp, 0..=0x024F | 0x1E00..=0x1EFF | 0x2C60..=0x2C7F | 0xA720..=0xA7FF)
}

pub fn classify_keysym(name: &str) -> Script {
    if NON_LATIN_PREFIXES.iter().any(|p| name.starts_with(p)) {
        return Script::NonLatin;
    }
    if let Some(hex) = name.strip_prefix('U')
        && (4..=6).contains(&hex.len())
        && let Ok(cp) = u32::from_str_radix(hex, 16)
    {
        return if is_latin_codepoint(cp) {
            Script::Latin
        } else {
            Script::NonLatin
        };
    }
    Script::Latin
}

fn group_index(text: &str) -> Option<usize> {
    text.trim()
        .strip_prefix("Group")
        .and_then(|n| n.parse::<usize>().ok())
        .filter(|n| *n >= 1)
        .map(|n| n - 1)
}

fn first_symbol(list: &str) -> Option<&str> {
    list.split(',').map(str::trim).find(|s| !s.is_empty())
}

fn key_body<'a>(keymap: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("key <{key}>");
    let start = keymap.find(&needle)? + needle.len();
    let rest = &keymap[start..];
    let end = rest.find("};")?;
    Some(&rest[..end])
}

fn level1_symbols(body: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(pos) = rest.find("symbols[") {
        rest = &rest[pos + "symbols[".len()..];
        let Some(close) = rest.find(']') else { break };
        let group = group_index(&rest[..close]);
        rest = &rest[close + 1..];
        let (Some(open), Some(end)) = (rest.find('['), rest.find(']')) else {
            break;
        };
        if let Some(group) = group
            && let Some(sym) = first_symbol(&rest[open + 1..end])
        {
            out.push((group, sym.to_owned()));
        }
        rest = &rest[end + 1..];
    }
    if out.is_empty()
        && let Some(open) = body.find('{')
    {
        let inner = body[open + 1..].trim_start();
        if let Some(list) = inner.strip_prefix('[')
            && let Some(end) = list.find(']')
            && let Some(sym) = first_symbol(&list[..end])
        {
            out.push((0, sym.to_owned()));
        }
    }
    out
}

fn group_names(keymap: &str) -> Vec<String> {
    let mut names: Vec<(usize, String)> = Vec::new();
    let mut rest = keymap;
    while let Some(pos) = rest.find("name[") {
        rest = &rest[pos + "name[".len()..];
        let Some(close) = rest.find(']') else { break };
        let group = group_index(&rest[..close]);
        rest = &rest[close + 1..];
        let Some(q1) = rest.find('"') else { break };
        let Some(q2) = rest[q1 + 1..].find('"') else {
            break;
        };
        if let Some(group) = group {
            names.push((group, rest[q1 + 1..q1 + 1 + q2].to_owned()));
        }
        rest = &rest[q1 + 1 + q2 + 1..];
    }
    let count = names.iter().map(|(g, _)| g + 1).max().unwrap_or(0);
    let mut out = vec![String::new(); count];
    for (g, name) in names {
        out[g] = name;
    }
    out
}

pub fn parse_keymap(keymap: &str) -> Vec<Layout> {
    let names = group_names(keymap);
    let count = names.len().max(1);
    let mut votes = vec![(0usize, 0usize); count];
    for key in LETTER_KEYS {
        let Some(body) = key_body(keymap, key) else {
            continue;
        };
        for (group, sym) in level1_symbols(body) {
            if group >= count {
                continue;
            }
            match classify_keysym(&sym) {
                Script::Latin => votes[group].0 += 1,
                Script::NonLatin => votes[group].1 += 1,
            }
        }
    }
    (0..count)
        .map(|g| Layout {
            name: names.get(g).cloned().unwrap_or_default(),
            script: if votes[g].1 > votes[g].0 {
                Script::NonLatin
            } else {
                Script::Latin
            },
        })
        .collect()
}

#[derive(Debug, Default)]
pub struct Switcher {
    layouts: Vec<Layout>,
    current: Option<u32>,
    last: [Option<u32>; 2],
}

impl Switcher {
    pub fn set_layouts(&mut self, layouts: Vec<Layout>) {
        self.layouts = layouts;
        for script in [Script::Latin, Script::NonLatin] {
            let i = script.index();
            if self.last[i].is_some_and(|g| self.script_of(g) != Some(script)) {
                self.last[i] = None;
            }
        }
        if self
            .current
            .is_some_and(|g| g as usize >= self.layouts.len())
        {
            self.current = None;
        }
        if let Some(g) = self.current {
            self.record(g);
        }
    }

    pub fn on_group(&mut self, group: u32) {
        self.current = Some(group);
        self.record(group);
    }

    fn record(&mut self, group: u32) {
        if let Some(script) = self.script_of(group) {
            self.last[script.index()] = Some(group);
        }
    }

    fn script_of(&self, group: u32) -> Option<Script> {
        self.layouts.get(group as usize).map(|l| l.script)
    }

    pub fn target(&self) -> Option<u32> {
        let current = self.current?;
        let wanted = self.script_of(current)?.opposite();
        self.last[wanted.index()]
            .filter(|g| self.script_of(*g) == Some(wanted))
            .or_else(|| {
                self.layouts
                    .iter()
                    .position(|l| l.script == wanted)
                    .map(|g| g as u32)
            })
    }

    pub fn status(&self) -> String {
        let mut out = String::new();
        for (g, layout) in self.layouts.iter().enumerate() {
            let g = g as u32;
            let mut marks = Vec::new();
            if self.current == Some(g) {
                marks.push("active");
            }
            if self.last[layout.script.index()] == Some(g) {
                marks.push("last used");
            }
            out.push_str(&format!(
                "{g}: {} [{}]{}\n",
                layout.name,
                layout.script,
                if marks.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", marks.join(", "))
                }
            ));
        }
        match self.target() {
            Some(t) => out.push_str(&format!("Caps Lock switches to group {t}\n")),
            None => out.push_str("Caps Lock has no target\n"),
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYMAP: &str = r#"
xkb_symbols "pc+se(us)+by:2+ru:3+inet(evdev)" {
	name[Group1]="Swedish (US)";
	name[Group2]="Belarusian";
	name[Group3]="Russian";
	key <AD01>               {
		symbols[Group1]= [               q,               Q ],
		symbols[Group2]= [ Cyrillic_shorti, Cyrillic_SHORTI ],
		symbols[Group3]= [ Cyrillic_shorti, Cyrillic_SHORTI ]
	};
	key <AC01>               {
		symbols[Group1]= [               a,               A ],
		symbols[Group2]= [     Cyrillic_ef,     Cyrillic_EF ],
		symbols[Group3]= [     Cyrillic_ef,     Cyrillic_EF ]
	};
	key <AC02>               {
		type[Group1]= "ALPHABETIC",
		symbols[Group1]= [               s,               S ],
		symbols[Group2]= [ Ukrainian_i, Ukrainian_I ],
		symbols[Group3]= [ Cyrillic_yeru, Cyrillic_YERU ]
	};
};
"#;

    fn layouts(scripts: &[Script]) -> Vec<Layout> {
        scripts
            .iter()
            .enumerate()
            .map(|(i, s)| Layout {
                name: format!("l{i}"),
                script: *s,
            })
            .collect()
    }

    #[test]
    fn parses_groups_and_scripts() {
        let parsed = parse_keymap(KEYMAP);
        let names: Vec<_> = parsed.iter().map(|l| l.name.as_str()).collect();
        let scripts: Vec<_> = parsed.iter().map(|l| l.script).collect();
        assert_eq!(names, ["Swedish (US)", "Belarusian", "Russian"]);
        assert_eq!(scripts, [Script::Latin, Script::NonLatin, Script::NonLatin]);
    }

    #[test]
    fn parses_single_group_keymap() {
        let keymap = "name[Group1]=\"English (US)\";\nkey <AC01> {\t[ a, A ] };\n";
        let parsed = parse_keymap(keymap);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].script, Script::Latin);
    }

    #[test]
    fn classifies_keysyms() {
        assert_eq!(classify_keysym("a"), Script::Latin);
        assert_eq!(classify_keysym("odiaeresis"), Script::Latin);
        assert_eq!(classify_keysym("U0101"), Script::Latin);
        assert_eq!(classify_keysym("Cyrillic_ef"), Script::NonLatin);
        assert_eq!(classify_keysym("Greek_alpha"), Script::NonLatin);
        assert_eq!(classify_keysym("U05D0"), Script::NonLatin);
    }

    #[test]
    fn toggles_between_last_used_layouts() {
        use Script::*;
        let mut s = Switcher::default();
        s.set_layouts(layouts(&[Latin, Latin, NonLatin, NonLatin]));
        s.on_group(1);
        assert_eq!(s.target(), Some(2), "falls back to first non-Latin");
        s.on_group(2);
        assert_eq!(s.target(), Some(1));
        s.on_group(3);
        assert_eq!(s.target(), Some(1));
        s.on_group(1);
        assert_eq!(s.target(), Some(3));
        s.on_group(0);
        assert_eq!(s.target(), Some(3));
        s.on_group(3);
        assert_eq!(s.target(), Some(0));
    }

    #[test]
    fn no_target_without_opposite_script() {
        let mut s = Switcher::default();
        s.set_layouts(layouts(&[Script::Latin, Script::Latin]));
        s.on_group(0);
        assert_eq!(s.target(), None);
    }

    #[test]
    fn group_before_keymap_is_recorded() {
        use Script::*;
        let mut s = Switcher::default();
        s.on_group(2);
        s.set_layouts(layouts(&[Latin, Latin, NonLatin]));
        s.on_group(1);
        assert_eq!(s.target(), Some(2));
    }

    #[test]
    fn layout_change_drops_stale_history() {
        use Script::*;
        let mut s = Switcher::default();
        s.set_layouts(layouts(&[Latin, NonLatin, NonLatin]));
        s.on_group(2);
        s.on_group(0);
        s.set_layouts(layouts(&[Latin, NonLatin, Latin]));
        assert_eq!(s.target(), Some(1));
    }
}
