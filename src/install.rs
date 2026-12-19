use crate::config;
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const RULES: &str = include_str!("../assets/xkb/rules/evdev");
const SYMBOLS: &str = include_str!("../assets/xkb/symbols/latn_caps");
const UNIT: &str = include_str!("../assets/cosmic-latn-caps.service");
const UNIT_NAME: &str = "cosmic-latn-caps.service";

pub struct Paths {
    bin: PathBuf,
    rules: PathBuf,
    symbols: PathBuf,
    unit: PathBuf,
    xkb_config: PathBuf,
    shortcuts: PathBuf,
}

impl Paths {
    pub fn from_env() -> Result<Self> {
        let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map_or_else(|| home.join(".config"), PathBuf::from);
        let cosmic = config.join("cosmic");
        Ok(Self {
            bin: home.join(".local/bin/cosmic-latn-caps"),
            rules: config.join("xkb/rules/evdev"),
            symbols: config.join("xkb/symbols/latn_caps"),
            unit: config.join("systemd/user").join(UNIT_NAME),
            xkb_config: cosmic.join("com.system76.CosmicComp/v1/xkb_config"),
            shortcuts: cosmic.join("com.system76.CosmicSettings.Shortcuts/v1/custom"),
        })
    }

    fn toggle_command(&self) -> String {
        let bin = self.bin.display().to_string();
        if bin.contains(char::is_whitespace) {
            format!("'{bin}' toggle")
        } else {
            format!("{bin} toggle")
        }
    }
}

fn read_optional(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn write(path: &Path, content: &str) -> Result<()> {
    println!("write {}", path.display());
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    fs::write(path, content).with_context(|| format!("cannot write {}", path.display()))
}

fn systemctl(args: &[&str]) -> Result<()> {
    let status = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .status()
        .context("cannot run systemctl")?;
    if !status.success() {
        bail!("systemctl --user {} failed: {status}", args.join(" "));
    }
    Ok(())
}

fn has_rule(text: &str) -> bool {
    text.lines().any(|line| {
        line.split_whitespace().collect::<String>() == "caps:latn_switch=+latn_caps(switch)"
    })
}

fn install_binary(paths: &Paths) -> Result<()> {
    let exe = std::env::current_exe().context("cannot find the running binary")?;
    if fs::canonicalize(&exe).ok() == fs::canonicalize(&paths.bin).ok() {
        return Ok(());
    }
    println!("copy {} to {}", exe.display(), paths.bin.display());
    let tmp = paths.bin.with_extension("tmp");
    fs::create_dir_all(tmp.parent().context("binary path has no parent")?)?;
    fs::copy(&exe, &tmp).with_context(|| format!("cannot write {}", tmp.display()))?;
    fs::rename(&tmp, &paths.bin).with_context(|| format!("cannot replace {}", paths.bin.display()))
}

pub fn install(paths: &Paths) -> Result<()> {
    let xkb_text = read_optional(&paths.xkb_config)?.with_context(|| {
        format!(
            "{} does not exist; add your keyboard layouts in COSMIC Settings first",
            paths.xkb_config.display()
        )
    })?;
    let new_xkb = config::add_option(&xkb_text)?;
    let shortcuts = read_optional(&paths.shortcuts)?;
    let new_shortcuts = config::add_shortcut(shortcuts.as_deref(), &paths.toggle_command())?;
    let mut missing_assets = Vec::new();
    for (path, content) in [(&paths.rules, RULES), (&paths.symbols, SYMBOLS)] {
        match read_optional(path)? {
            None => missing_assets.push((path, content)),
            Some(text) if text == content || (content == RULES && has_rule(&text)) => {}
            Some(_) => bail!(
                "{} exists and is not from cosmic-latn-caps; merge it by hand (see README)",
                path.display()
            ),
        }
    }

    install_binary(paths)?;
    for (path, content) in &missing_assets {
        write(path, content)?;
    }
    if read_optional(&paths.unit)?.as_deref() != Some(UNIT) {
        write(&paths.unit, UNIT)?;
    }
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", UNIT_NAME])?;
    systemctl(&["restart", UNIT_NAME])?;
    if let Some(text) = new_shortcuts {
        write(&paths.shortcuts, &text)?;
    }
    let reload_keymap = !missing_assets.is_empty();
    if let Some(text) = new_xkb.or_else(|| reload_keymap.then_some(xkb_text)) {
        write(&paths.xkb_config, &text)?;
    }

    println!(
        "Installed. Caps Lock now switches between the last-used Latin and non-Latin layouts.\n\n\
         WARNING: log out and log in, if this is the first install. COSMIC reads\n\
         ~/.config/xkb only if the directory existed at login. Until then, Caps Lock\n\
         also turns on capitals."
    );
    Ok(())
}

fn remove_if_ours(path: &Path, ours: &str) -> Result<()> {
    match read_optional(path)? {
        Some(text) if text == ours => {
            println!("remove {}", path.display());
            fs::remove_file(path).with_context(|| format!("cannot remove {}", path.display()))
        }
        Some(_) => {
            println!("keep {}: it is not from cosmic-latn-caps", path.display());
            Ok(())
        }
        None => Ok(()),
    }
}

pub fn uninstall(paths: &Paths) -> Result<()> {
    if let Some(text) = read_optional(&paths.xkb_config)?
        && let Some(new) = config::remove_option(&text)?
    {
        write(&paths.xkb_config, &new)?;
    }
    if let Some(text) = read_optional(&paths.shortcuts)?
        && let Some(new) = config::remove_shortcut(&text, &paths.toggle_command())
    {
        write(&paths.shortcuts, &new)?;
    }
    if paths.unit.exists() {
        systemctl(&["disable", "--now", UNIT_NAME])?;
        remove_if_ours(&paths.unit, UNIT)?;
        systemctl(&["daemon-reload"])?;
    }
    remove_if_ours(&paths.rules, RULES)?;
    remove_if_ours(&paths.symbols, SYMBOLS)?;
    if paths.bin.exists() {
        println!("remove {}", paths.bin.display());
        fs::remove_file(&paths.bin)?;
    }
    println!("Uninstalled. Caps Lock works as before.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_rule_in_merged_rules_file() {
        assert!(has_rule(RULES));
        let merged = "! include %S/evdev\n\n! option = symbols\n  custom:foo = +custom(foo)\n  caps:latn_switch\t= +latn_caps(switch)\n";
        assert!(has_rule(merged));
        assert!(!has_rule("! include %S/evdev\n"));
    }
}
