use crate::layouts::{Switcher, parse_keymap};
use anyhow::{Context, Result, bail};
use cosmic_protocols::keyboard_layout::v1::client::{
    zcosmic_keyboard_layout_manager_v1::ZcosmicKeyboardLayoutManagerV1,
    zcosmic_keyboard_layout_v1::{self, ZcosmicKeyboardLayoutV1},
};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::FileExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_keyboard, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};

fn debug() -> bool {
    static DEBUG: OnceLock<bool> = OnceLock::new();
    *DEBUG.get_or_init(|| std::env::var_os("COSMIC_LATN_CAPS_DEBUG").is_some_and(|v| v == "1"))
}

pub fn socket_path() -> Result<PathBuf> {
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
        let text = String::from_utf8_lossy(&buf);
        let layouts = parse_keymap(text.trim_end_matches('\0'));
        for (g, l) in layouts.iter().enumerate() {
            eprintln!("layout {g}: {} [{}]", l.name, l.script);
        }
        app.shared.lock().unwrap().switcher.set_layouts(layouts);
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

fn toggle(shared: &Mutex<Shared>, conn: &Connection) -> Result<String> {
    let mut shared = shared.lock().unwrap();
    let Some(layout) = shared.layout.clone() else {
        bail!("no keyboard yet");
    };
    let Some(target) = shared.switcher.target() else {
        bail!("no layout of the other script to switch to");
    };
    layout.set_group(target);
    shared.switcher.on_group(target);
    drop(shared);
    conn.flush()
        .context("cannot flush the Wayland connection")?;
    Ok(format!("switched to group {target}"))
}

fn handle_client(stream: UnixStream, shared: &Mutex<Shared>, conn: &Connection) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line)?;
    let reply = match line.trim() {
        "toggle" => match toggle(shared, conn) {
            Ok(msg) => format!("ok {msg}\n"),
            Err(err) => format!("error {err:#}\n"),
        },
        "status" => format!("ok\n{}", shared.lock().unwrap().switcher.status()),
        other => format!("error unknown command {other:?}\n"),
    };
    (&stream).write_all(reply.as_bytes())?;
    Ok(())
}

fn bind_socket(path: &Path) -> Result<UnixListener> {
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            bail!("another instance listens on {}", path.display());
        }
        std::fs::remove_file(path)
            .with_context(|| format!("cannot remove stale socket {}", path.display()))?;
    }
    UnixListener::bind(path).with_context(|| format!("cannot listen on {}", path.display()))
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
    let listener = bind_socket(&path)?;
    eprintln!("listening on {}", path.display());
    {
        let conn = conn.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let result = stream
                    .map_err(anyhow::Error::from)
                    .and_then(|s| handle_client(s, &shared, &conn));
                if let Err(err) = result {
                    eprintln!("warning: control client failed: {err:#}");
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

pub fn request(command: &str) -> Result<String> {
    let path = socket_path()?;
    let mut stream = UnixStream::connect(&path).with_context(|| {
        format!(
            "cannot connect to {}; is the cosmic-latn-caps service running?",
            path.display()
        )
    })?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(format!("{command}\n").as_bytes())?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf)?;
    let reply = String::from_utf8_lossy(&buf);
    match reply.strip_prefix("ok") {
        Some(rest) => Ok(rest.trim_start_matches([' ', '\n']).to_owned()),
        None => bail!(
            "{}",
            reply.strip_prefix("error ").unwrap_or(&reply).trim_end()
        ),
    }
}
