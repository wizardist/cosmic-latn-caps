use crate::layouts::{Switcher, parse_keymap};
use anyhow::{Context, Result};
use cosmic_protocols::keyboard_layout::v1::client::{
    zcosmic_keyboard_layout_manager_v1::ZcosmicKeyboardLayoutManagerV1,
    zcosmic_keyboard_layout_v1::{self, ZcosmicKeyboardLayoutV1},
};
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_keyboard, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};

fn debug() -> bool {
    static DEBUG: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os("COSMIC_LATN_CAPS_DEBUG").is_some_and(|v| v == "1"));
    *DEBUG
}

fn socket_path() -> Result<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
    Ok(PathBuf::from(dir).join("cosmic-latn-caps.sock"))
}

#[derive(Default)]
struct Shared {
    switcher: Switcher,
    layout: Option<ZcosmicKeyboardLayoutV1>,
}

struct App {
    manager: ZcosmicKeyboardLayoutManagerV1,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    shared: Arc<Mutex<Shared>>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for App {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for App {
    fn event(
        app: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        else {
            return;
        };
        if caps.contains(wl_seat::Capability::Keyboard) && app.keyboard.is_none() {
            let keyboard = seat.get_keyboard(qh, ());
            let layout = app.manager.get_keyboard_layout(&keyboard, qh, ());
            app.shared.lock().unwrap().layout = Some(layout);
            app.keyboard = Some(keyboard);
            eprintln!("tracking the seat keyboard");
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for App {
    fn event(
        app: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let wl_keyboard::Event::Keymap { format, fd, size } = event else {
            return;
        };
        if format != WEnum::Value(wl_keyboard::KeymapFormat::XkbV1) {
            eprintln!("warning: ignoring keymap in unknown format {format:?}");
            return;
        }
        let mut buf = vec![0u8; size as usize];
        if let Err(err) = File::from(fd).read_exact_at(&mut buf, 0) {
            eprintln!("error: cannot read keymap: {err}");
            return;
        }
        let keymap = String::from_utf8(buf)
            .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned());
        let latin = parse_keymap(&keymap);
        for (group, latin) in latin.iter().enumerate() {
            let script = if *latin { "Latin" } else { "non-Latin" };
            eprintln!("layout {group}: {script}");
        }
        app.shared.lock().unwrap().switcher.set_layouts(latin);
    }
}

impl Dispatch<ZcosmicKeyboardLayoutV1, ()> for App {
    fn event(
        app: &mut Self,
        _: &ZcosmicKeyboardLayoutV1,
        event: zcosmic_keyboard_layout_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zcosmic_keyboard_layout_v1::Event::Group { group } = event {
            if debug() {
                eprintln!("active group {group}");
            }
            app.shared.lock().unwrap().switcher.on_group(group);
        }
    }
}

delegate_noop!(App: ignore ZcosmicKeyboardLayoutManagerV1);

fn toggle(shared: &Mutex<Shared>, conn: &Connection) -> Result<u32> {
    let mut shared = shared.lock().unwrap();
    let layout = shared.layout.clone().context("no keyboard yet")?;
    let target = shared
        .switcher
        .target()
        .context("no layout of the other script to switch to")?;
    layout.set_group(target);
    shared.switcher.on_group(target);
    drop(shared);
    conn.flush()
        .context("cannot flush the Wayland connection")?;
    Ok(target)
}

pub fn run() -> Result<()> {
    let conn = Connection::connect_to_env().context("cannot connect to the Wayland compositor")?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();
    let manager: ZcosmicKeyboardLayoutManagerV1 = globals
        .bind(&qh, 1..=1, ())
        .context("the compositor does not offer zcosmic_keyboard_layout_manager_v1")?;
    let _seat: wl_seat::WlSeat = globals
        .bind(&qh, 1..=7, ())
        .context("the compositor does not offer wl_seat")?;

    let shared = Arc::new(Mutex::new(Shared::default()));
    let mut app = App {
        manager,
        keyboard: None,
        shared: shared.clone(),
    };

    let path = socket_path()?;
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)
        .with_context(|| format!("cannot listen on {}", path.display()))?;
    eprintln!("listening on {}", path.display());
    {
        let conn = conn.clone();
        std::thread::spawn(move || {
            for _client in listener.incoming().flatten() {
                match toggle(&shared, &conn) {
                    Ok(group) if debug() => eprintln!("switched to group {group}"),
                    Ok(_) => {}
                    Err(err) => eprintln!("warning: cannot toggle: {err:#}"),
                }
            }
        });
    }

    loop {
        queue
            .blocking_dispatch(&mut app)
            .context("Wayland connection failed")?;
    }
}

pub fn request_toggle() -> Result<()> {
    let path = socket_path()?;
    UnixStream::connect(&path).with_context(|| {
        format!(
            "cannot connect to {}; is the cosmic-latn-caps service running?",
            path.display()
        )
    })?;
    Ok(())
}
