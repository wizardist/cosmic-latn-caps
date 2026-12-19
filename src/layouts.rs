const LETTER_KEYS: [&str; 26] = [
    "AD01", "AD02", "AD03", "AD04", "AD05", "AD06", "AD07", "AD08", "AD09", "AD10", "AC01", "AC02",
    "AC03", "AC04", "AC05", "AC06", "AC07", "AC08", "AC09", "AB01", "AB02", "AB03", "AB04", "AB05",
    "AB06", "AB07",
];

fn is_ascii_letter(keysym: &str) -> bool {
    keysym.len() == 1 && keysym.as_bytes()[0].is_ascii_alphabetic()
}

fn level1_symbols(body: &str) -> impl Iterator<Item = (usize, &str)> {
    body.split("symbols[Group").skip(1).filter_map(|chunk| {
        let (number, rest) = chunk.split_once(']')?;
        let group = number.parse::<usize>().ok()?.checked_sub(1)?;
        let first = rest.split_once('[')?.1.split([',', ']']).next()?.trim();
        Some((group, first))
    })
}

/// Tells for each group if most of its letter keys type ASCII letters.
pub fn parse_keymap(keymap: &str) -> Vec<bool> {
    let mut scores: Vec<i32> = Vec::new();
    let mut seen = [false; LETTER_KEYS.len()];
    for chunk in keymap.split("key <").skip(1) {
        let Some((name, rest)) = chunk.split_once('>') else {
            continue;
        };
        let Some(index) = LETTER_KEYS.iter().position(|&key| key == name) else {
            continue;
        };
        if std::mem::replace(&mut seen[index], true) {
            continue;
        }
        let body = rest.find("};").map_or("", |end| &rest[..end]);
        for (group, keysym) in level1_symbols(body) {
            if scores.len() <= group {
                scores.resize(group + 1, 0);
            }
            scores[group] += if is_ascii_letter(keysym) { 1 } else { -1 };
        }
        if seen.iter().all(|&seen| seen) {
            break;
        }
    }
    scores.into_iter().map(|score| score >= 0).collect()
}

#[derive(Debug, Default)]
pub struct Switcher {
    latin: Vec<bool>,
    current: Option<u32>,
    last: [Option<u32>; 2],
}

impl Switcher {
    pub fn set_layouts(&mut self, latin: Vec<bool>) {
        self.latin = latin;
        self.last = [None; 2];
        if let Some(group) = self.current {
            self.record(group);
        }
    }

    pub fn on_group(&mut self, group: u32) {
        self.current = Some(group);
        self.record(group);
    }

    fn record(&mut self, group: u32) {
        if let Some(&latin) = self.latin.get(group as usize) {
            self.last[latin as usize] = Some(group);
        }
    }

    pub fn target(&self) -> Option<u32> {
        let wanted = !*self.latin.get(self.current? as usize)?;
        self.last[wanted as usize].or_else(|| {
            let group = self.latin.iter().position(|&latin| latin == wanted)?;
            Some(group as u32)
        })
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

    const L: bool = true;
    const N: bool = false;

    #[test]
    fn parses_scripts_of_groups() {
        assert_eq!(parse_keymap(KEYMAP), [L, N, N]);
    }

    #[test]
    fn uses_first_definition_of_a_key() {
        let keymap = "\
key <AC01> { symbols[Group1]= [ a, A ], symbols[Group2]= [ Cyrillic_ef ] };
key <AC01> { symbols[Group1]= [ Cyrillic_ef ], symbols[Group2]= [ Cyrillic_ef ] };
key <AC01> { symbols[Group1]= [ Cyrillic_ef ], symbols[Group2]= [ Cyrillic_ef ] };
";
        assert_eq!(parse_keymap(keymap), [L, N]);
    }

    #[test]
    fn single_group_keymap_has_no_groups_to_switch() {
        let keymap = "name[Group1]=\"English (US)\";\nkey <AC01> {\t[ a, A ] };\n";
        assert!(parse_keymap(keymap).is_empty());
    }

    #[test]
    fn toggles_between_last_used_layouts() {
        let mut s = Switcher::default();
        s.set_layouts(vec![L, L, N, N]);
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
        s.set_layouts(vec![L, L]);
        s.on_group(0);
        assert_eq!(s.target(), None);
    }

    #[test]
    fn group_before_keymap_is_recorded() {
        let mut s = Switcher::default();
        s.on_group(2);
        s.set_layouts(vec![L, L, N]);
        s.on_group(1);
        assert_eq!(s.target(), Some(2));
    }

    #[test]
    fn layout_change_drops_history() {
        let mut s = Switcher::default();
        s.set_layouts(vec![L, N, N]);
        s.on_group(2);
        s.on_group(0);
        s.set_layouts(vec![L, N, L]);
        assert_eq!(s.target(), Some(1));
    }
}
