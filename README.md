# cosmic-latn-caps

Caps Lock switches between your last-used Latin and non-Latin keyboard layouts
in COSMIC, the way
[macOS does it](https://support.apple.com/en-mn/guide/mac-help/mchl84525d76/mac).

Say your layouts are Swedish, Belarusian and Russian:

1. Swedish is active. Caps Lock selects Belarusian, the first non-Latin layout.
2. Caps Lock goes back to Swedish.
3. Super+Space selects Russian. Caps Lock goes to Swedish.
4. Caps Lock now goes to Russian, because Russian was the last non-Latin
   layout you used.

Caps Lock no longer turns on capitals, not even with Shift.

The program patches nothing in COSMIC. It uses only public COSMIC and
libxkbcommon interfaces.

## How it works

**XKB option.** XKB normally turns on the lock before the compositor sees the
key. A user XKB option, `caps:latn_switch`, removes that. Caps Lock still sends
the `Caps_Lock` keysym, but it does nothing else. The rules and symbols live in
`~/.config/xkb`, where libxkbcommon looks for user files.

**Shortcut.** A COSMIC custom shortcut binds Caps Lock to
`cosmic-latn-caps toggle`. COSMIC Settings does not let you pick Caps Lock,
but the compositor accepts the binding from the config file.

**Helper.** `cosmic-latn-caps run` is a small Wayland client that a systemd
user service starts with the session. It:

- reads the keymap and decides from the letter keys if each layout is Latin
  or not, so there is no list of layout names to keep up to date;
- follows every layout change, from Super+Space too, through COSMIC's
  `zcosmic_keyboard_layout_v1` protocol;
- on `toggle`, selects the last-used layout of the other script.

## Requirements

- cosmic-comp from July 2026 or later (it has `zcosmic_keyboard_layout_v1`).
- [mise](https://mise.jdx.dev/) to build.

## Install

```sh
mise install       # Rust toolchain from mise.toml
mise run install   # build, then install
```

Then **log out and log in**, if this is the first install. COSMIC looks in
`~/.config/xkb` only if the directory existed at login. Until you log in
again, Caps Lock switches the layout and also turns on capitals.

What `install` does:

1. Stops if something else already uses Caps Lock, in the shortcuts or the XKB
   options.
2. Copies the binary to `~/.local/bin`.
3. Writes the XKB files.
4. Enables and starts the service.
5. Adds the shortcut.
6. Adds the option to `xkb_config`, so COSMIC loads the new keymap.

It is safe to run again: files that are already correct stay as they are. To
upgrade, run it again.

## Uninstall

```sh
cosmic-latn-caps uninstall
```

`uninstall` removes the XKB option first, so Caps Lock works normally at
once. Then it removes the shortcut, the service, the XKB files and the binary.
It keeps files that it did not write, and the empty `~/.config/xkb`
directories, so a later install needs no new login.

## Commands

| Command | What it does |
|---------|--------------|
| `run` | Runs the helper. The service starts it. |
| `toggle` | Switches to the last-used layout of the other script. Caps Lock runs it. |
| `install` | Installs everything. |
| `uninstall` | Removes what `install` added. |

## Files

| File | Change |
|------|--------|
| `~/.local/bin/cosmic-latn-caps` | The binary |
| `~/.config/xkb/rules/evdev` | Rules with the `caps:latn_switch` option |
| `~/.config/xkb/symbols/latn_caps` | The Caps Lock key |
| `~/.config/systemd/user/cosmic-latn-caps.service` | The service |
| `~/.config/cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom` | `install` adds one shortcut |
| `~/.config/cosmic/com.system76.CosmicComp/v1/xkb_config` | `install` adds one option |

The program edits the COSMIC files as text and touches only its own entry. It
expects the format that COSMIC writes, and stops if a file looks different.

## Known limits

- In COSMIC Settings, choosing anything under *Keyboard > Special character
  keys > Caps Lock* removes all `caps:*` options, this one too. Run `install`
  again afterwards.
- If you already have your own `~/.config/xkb/rules/evdev`, `install` stops.
  Add these lines to it and run `install` again:

  ```
  ! option = symbols
    caps:latn_switch = +latn_caps(switch)
  ```

  An existing `~/.config/xkb/symbols/latn_caps` with other content also stops
  `install`.
- A layout counts as Latin when most of its 26 letter keys type the ASCII
  letters `a` to `z`. All other layouts count as non-Latin.
- `zcosmic_keyboard_layout_v1` is unstable. A COSMIC release can change it.
- The helper tracks only the first keyboard of the first seat.

## Troubleshooting

```sh
systemctl --user status cosmic-latn-caps
journalctl --user -u cosmic-latn-caps -f
```

The log shows the script of each layout and every failed toggle.

Set `COSMIC_LATN_CAPS_DEBUG=1` in the service to log every layout change.
