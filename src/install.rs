use crate::ron_edit::{self, Change};
use crate::xkb::{self, Includes};
use anyhow::{Context, Result, bail};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub const RULES: &str = include_str!("../assets/xkb/rules/evdev");
pub const SYMBOLS: &str = include_str!("../assets/xkb/symbols/latn_caps");
const PREVIOUS_SYMBOLS: &[&str] = &[r#"partial modifier_keys
xkb_symbols "switch" {
    replace key <CAPS> {
        type[Group1] = "TWO_LEVEL",
        symbols[Group1] = [ Caps_Lock, Caps_Lock ],
        actions[Group1] = [ NoAction(), LockMods(modifiers = Lock) ]
    };
};
"#];
const UNIT: &str = include_str!("../assets/cosmic-latn-caps.service");
const UNIT_NAME: &str = "cosmic-latn-caps.service";
const SYSTEM_XKB: &str = "/usr/share/X11/xkb";

pub struct Paths {
    bin: PathBuf,
    rules: PathBuf,
    symbols: PathBuf,
    unit: PathBuf,
    xkb_config: PathBuf,
    shortcuts: PathBuf,
    backups: PathBuf,
}

impl Paths {
    pub fn from_env() -> Result<Self> {
        let home = PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?);
        let xdg = |var: &str, fallback: &str| {
            std::env::var_os(var)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(fallback))
        };
        let config = xdg("XDG_CONFIG_HOME", ".config");
        let state = xdg("XDG_STATE_HOME", ".local/state");
        let cosmic = config.join("cosmic");
        Ok(Self {
            bin: home.join(".local/bin/cosmic-latn-caps"),
            rules: config.join("xkb/rules/evdev"),
            symbols: config.join("xkb/symbols/latn_caps"),
            unit: config.join("systemd/user").join(UNIT_NAME),
            xkb_config: cosmic.join("com.system76.CosmicComp/v1/xkb_config"),
            shortcuts: cosmic.join("com.system76.CosmicSettings.Shortcuts/v1/custom"),
            backups: state.join("cosmic-latn-caps/backup"),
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

fn write_atomic(path: &Path, content: &[u8]) -> Result<()> {
    let dir = path.parent().context("path has no parent")?;
    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let name = path.file_name().context("path has no file name")?;
    let tmp = dir.join(format!(".{}.tmp", name.to_string_lossy()));
    fs::write(&tmp, content).with_context(|| format!("cannot write {}", tmp.display()))?;
    if let Ok(meta) = fs::metadata(path) {
        fs::set_permissions(&tmp, meta.permissions())?;
    }
    fs::rename(&tmp, path).with_context(|| format!("cannot replace {}", path.display()))
}

fn backup(paths: &Paths, path: &Path, content: &str) -> Result<()> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    fs::create_dir_all(&paths.backups)?;
    let target = (0..)
        .map(|n| paths.backups.join(format!("{name}.{stamp}.{n}")))
        .find(|p| !p.exists())
        .context("no free backup name")?;
    fs::write(&target, content).with_context(|| format!("cannot write {}", target.display()))?;
    println!("  backup: {}", target.display());
    Ok(())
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

enum AssetState {
    Missing,
    Ours,
    Outdated(String),
}

fn has_rule(text: &str) -> bool {
    text.lines().any(|line| {
        line.split_whitespace().collect::<String>() == "caps:latn_switch=+latn_caps(switch)"
    })
}

fn asset_state(path: &Path, expected: &str) -> Result<AssetState> {
    match read_optional(path)? {
        None => Ok(AssetState::Missing),
        Some(text) if text == expected => Ok(AssetState::Ours),
        Some(text) if expected == RULES && has_rule(&text) => Ok(AssetState::Ours),
        Some(text) if expected == SYMBOLS && PREVIOUS_SYMBOLS.contains(&text.as_str()) => {
            Ok(AssetState::Outdated(text))
        }
        Some(_) => bail!(
            "{} exists and is not from cosmic-latn-caps; merge it by hand (see README)",
            path.display()
        ),
    }
}

fn verify_embedded(names: &ron_edit::XkbNames, options: &str) -> Result<()> {
    let dir = std::env::temp_dir().join(format!("cosmic-latn-caps-{}", std::process::id()));
    let result = (|| {
        write_atomic(&dir.join("rules/evdev"), RULES.as_bytes())?;
        write_atomic(&dir.join("symbols/latn_caps"), SYMBOLS.as_bytes())?;
        xkb::verify(
            names,
            options,
            Includes::Only(&[&dir, Path::new(SYSTEM_XKB)]),
        )
    })();
    let _ = fs::remove_dir_all(&dir);
    result
}

fn read_xkb_config(paths: &Paths) -> Result<(String, ron_edit::XkbNames)> {
    let text = read_optional(&paths.xkb_config)?.with_context(|| {
        format!(
            "{} does not exist; add your keyboard layouts in COSMIC Settings first",
            paths.xkb_config.display()
        )
    })?;
    let names = ron_edit::read_xkb(&text)?;
    Ok((text, names))
}

pub fn check(paths: &Paths) -> Result<()> {
    let (_, names) = read_xkb_config(paths)?;
    let options = ron_edit::with_option(names.options.as_deref())?;
    println!(
        "layouts:  {} (variants \"{}\")",
        names.layout, names.variant
    );
    println!("options:  {options}");
    verify_embedded(&names, &options)?;
    println!(
        "The keymap compiles. Caps Lock sends Caps_Lock and never turns on the lock, also with Shift."
    );
    Ok(())
}

fn install_binary(paths: &Paths, dry_run: bool) -> Result<()> {
    let exe = std::env::current_exe().context("cannot find the running binary")?;
    if fs::canonicalize(&exe).ok() == fs::canonicalize(&paths.bin).ok() {
        println!("binary: {} is already in place", paths.bin.display());
        return Ok(());
    }
    println!("binary: copy {} to {}", exe.display(), paths.bin.display());
    if !dry_run {
        write_atomic(&paths.bin, &fs::read(&exe)?)?;
        fs::set_permissions(&paths.bin, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

struct Written {
    path: PathBuf,
    previous: Option<String>,
}

fn install_assets(paths: &Paths, dry_run: bool) -> Result<Vec<Written>> {
    let mut written = Vec::new();
    for (path, content) in [(&paths.rules, RULES), (&paths.symbols, SYMBOLS)] {
        let previous = match asset_state(path, content)? {
            AssetState::Ours => {
                println!("xkb: {} is already in place", path.display());
                continue;
            }
            AssetState::Missing => {
                println!("xkb: write {}", path.display());
                None
            }
            AssetState::Outdated(old) => {
                println!("xkb: update {}", path.display());
                Some(old)
            }
        };
        if !dry_run {
            write_atomic(path, content.as_bytes())?;
        }
        written.push(Written {
            path: path.clone(),
            previous,
        });
    }
    Ok(written)
}

fn restore(written: Vec<Written>) {
    for w in written {
        let _ = match w.previous {
            Some(old) => write_atomic(&w.path, old.as_bytes()),
            None => fs::remove_file(&w.path).map_err(Into::into),
        };
    }
}

fn apply_change(
    paths: &Paths,
    path: &Path,
    old: Option<&str>,
    change: Change,
    what: &str,
    dry_run: bool,
) -> Result<()> {
    let Change::Changed(new) = change else {
        println!("{what}: {} needs no change", path.display());
        return Ok(());
    };
    println!("{what}: update {}", path.display());
    if dry_run {
        println!("--- new content ---\n{new}\n-------------------");
        return Ok(());
    }
    if let Some(old) = old {
        backup(paths, path, old)?;
    }
    write_atomic(path, new.as_bytes())
}

pub fn install(paths: &Paths, dry_run: bool) -> Result<()> {
    if !std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|p| p == "COSMIC")) {
        println!("warning: XDG_CURRENT_DESKTOP does not contain COSMIC");
    }

    let (xkb_text, names) = read_xkb_config(paths)?;
    let xkb_change = ron_edit::add_option(&xkb_text)?;
    let options = ron_edit::with_option(names.options.as_deref())?;
    let shortcuts_text = read_optional(&paths.shortcuts)?;
    let shortcut_change =
        ron_edit::add_shortcut(shortcuts_text.as_deref(), &paths.toggle_command())?;
    asset_state(&paths.rules, RULES)?;
    asset_state(&paths.symbols, SYMBOLS)?;
    verify_embedded(&names, &options).context("the XKB option does not work with your layouts")?;
    println!("preflight: the keymap compiles with \"{options}\"");

    install_binary(paths, dry_run)?;

    let written = install_assets(paths, dry_run)?;
    let assets_changed = !written.is_empty();
    if !dry_run && let Err(err) = xkb::verify(&names, &options, Includes::Default) {
        restore(written);
        return Err(err.context("libxkbcommon does not pick up the files in ~/.config/xkb"));
    }

    match read_optional(&paths.unit)? {
        Some(text) if text == UNIT => {
            println!("service: {} is already in place", paths.unit.display())
        }
        _ => {
            println!("service: write {}", paths.unit.display());
            if !dry_run {
                write_atomic(&paths.unit, UNIT.as_bytes())?;
            }
        }
    }
    println!("service: enable and restart {UNIT_NAME}");
    if !dry_run {
        systemctl(&["daemon-reload"])?;
        systemctl(&["enable", UNIT_NAME])?;
        systemctl(&["restart", UNIT_NAME])?;
    }

    apply_change(
        paths,
        &paths.shortcuts,
        shortcuts_text.as_deref(),
        shortcut_change,
        "shortcut",
        dry_run,
    )?;
    let xkb_change = match xkb_change {
        Change::Unchanged if assets_changed => {
            println!("xkb_config: rewrite unchanged, so that COSMIC loads the new keymap");
            Change::Changed(xkb_text.clone())
        }
        other => other,
    };
    apply_change(
        paths,
        &paths.xkb_config,
        Some(&xkb_text),
        xkb_change,
        "xkb_config",
        dry_run,
    )?;

    if dry_run {
        println!("Dry run: nothing changed.");
    } else {
        println!(
            "Installed. Caps Lock now switches between the last-used Latin and non-Latin layouts.\n\n\
             WARNING: log out and log in, if this is the first install. COSMIC reads\n\
             ~/.config/xkb only if the directory existed at login. Until then, Caps Lock\n\
             also turns on capitals."
        );
    }
    Ok(())
}

fn remove_if_ours(path: &Path, known: &[&str], dry_run: bool) -> Result<()> {
    match read_optional(path)? {
        None => {}
        Some(text) if known.contains(&text.as_str()) => {
            println!("remove {}", path.display());
            if !dry_run {
                fs::remove_file(path)?;
            }
        }
        Some(_) => println!("keep {}: it is not from cosmic-latn-caps", path.display()),
    }
    Ok(())
}

pub fn uninstall(paths: &Paths, dry_run: bool) -> Result<()> {
    if let Some(text) = read_optional(&paths.xkb_config)? {
        let change = ron_edit::remove_option(&text)?;
        apply_change(
            paths,
            &paths.xkb_config,
            Some(&text),
            change,
            "xkb_config",
            dry_run,
        )?;
    }
    if let Some(text) = read_optional(&paths.shortcuts)? {
        let change = ron_edit::remove_shortcut(&text, "cosmic-latn-caps")?;
        apply_change(
            paths,
            &paths.shortcuts,
            Some(&text),
            change,
            "shortcut",
            dry_run,
        )?;
    }

    if paths.unit.exists() {
        println!("service: disable and stop {UNIT_NAME}");
        if !dry_run {
            systemctl(&["disable", "--now", UNIT_NAME])?;
        }
        remove_if_ours(&paths.unit, &[UNIT], dry_run)?;
        if !dry_run {
            systemctl(&["daemon-reload"])?;
        }
    }

    remove_if_ours(&paths.rules, &[RULES], dry_run)?;
    let symbols: Vec<&str> = std::iter::once(SYMBOLS)
        .chain(PREVIOUS_SYMBOLS.iter().copied())
        .collect();
    remove_if_ours(&paths.symbols, &symbols, dry_run)?;

    if paths.bin.exists() {
        println!("remove {}", paths.bin.display());
        if !dry_run {
            fs::remove_file(&paths.bin)?;
        }
    }
    println!(
        "{}",
        if dry_run {
            "Dry run: nothing changed."
        } else {
            "Uninstalled. Caps Lock works as before."
        }
    );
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
