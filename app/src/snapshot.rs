//! `--snapshot <dir>`: renders every screen with sample data, light and dark, at a laptop and a
//! narrow width, into PNG files for review at 100 %. Built only with the `snapshot` feature.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, LogicalSize, ModelRc, SharedString, VecModel};

use crate::{
    DeviceRow, DevicesState, MainWindow, ReceiveStage, ReceiveState, SendStage, SendState,
    SettingsState, Theme, TransferRow, TransfersState,
};

const TICKET: &str = "sluice10405srcebm3zsvynnz06fke15e8c15c8zkcpmqe6p378jtxr1tyv730602p10002nbm06060n00mbaq80c0j800t00djxzap";

#[derive(Clone, Copy)]
enum Scene {
    Empty,
    Busy,
    Devices,
    Settings,
    /// The tray's Quit while transfers run, over a window with a settings notice.
    Quit,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Self::Empty => "home-empty",
            Self::Busy => "home-busy",
            Self::Devices => "devices",
            Self::Settings => "settings",
            Self::Quit => "quit",
        }
    }
}

struct Shot {
    scene: Scene,
    width: f32,
    height: f32,
    dark: bool,
    file: PathBuf,
}

/// Renders every shot into `dir` and returns once the last is written.
pub fn run(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut shots = Vec::new();
    for (width, height, label) in [(1180.0, 820.0, "wide"), (720.0, 1000.0, "narrow")] {
        for dark in [false, true] {
            for scene in [
                Scene::Empty,
                Scene::Busy,
                Scene::Devices,
                Scene::Settings,
                Scene::Quit,
            ] {
                let scheme = if dark { "dark" } else { "light" };
                let file = dir.join(format!("app-{}-{label}-{scheme}.png", scene.name()));
                shots.push(Shot {
                    scene,
                    width,
                    height,
                    dark,
                    file,
                });
            }
        }
    }
    let window = MainWindow::new().map_err(|e| e.to_string())?;
    window.global::<Theme>().set_mono(crate::MONO.into());
    window.show().map_err(|e| e.to_string())?;

    let shots = Rc::new(shots);
    let next = Rc::new(Cell::new(0_usize));
    let settled = Rc::new(Cell::new(false));
    let failure: Rc<RefCell<Option<String>>> = Rc::default();
    let timer = slint::Timer::default();
    let weak = window.as_weak();
    let (shots_t, next_t, failure_t) = (shots.clone(), next.clone(), failure.clone());
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(150),
        move || {
            let Some(window) = weak.upgrade() else { return };
            let Some(shot) = shots_t.get(next_t.get()) else {
                let _ = slint::quit_event_loop();
                return;
            };
            // Each shot gets one tick to lay out and paint before it is captured.
            if !settled.get() {
                stage(&window, shot);
                settled.set(true);
                return;
            }
            window.invoke_forget_focus();
            if let Err(error) = capture(&window, &shot.file) {
                *failure_t.borrow_mut() = Some(error);
                let _ = slint::quit_event_loop();
                return;
            }
            println!("{}", shot.file.display());
            settled.set(false);
            next_t.set(next_t.get() + 1);
        },
    );
    slint::run_event_loop_until_quit().map_err(|e| e.to_string())?;
    drop(timer);
    match failure.borrow_mut().take() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn capture(window: &MainWindow, file: &Path) -> Result<(), String> {
    let buffer = window.window().take_snapshot().map_err(|e| e.to_string())?;
    let image =
        image::RgbaImage::from_raw(buffer.width(), buffer.height(), buffer.as_bytes().to_vec())
            .ok_or("the snapshot has the wrong size")?;
    image.save(file).map_err(|e| e.to_string())
}

fn strings(items: &[&str]) -> ModelRc<SharedString> {
    ModelRc::from(Rc::new(VecModel::from(
        items
            .iter()
            .map(|s| SharedString::from(*s))
            .collect::<Vec<_>>(),
    )))
}

fn stage(window: &MainWindow, shot: &Shot) {
    window
        .window()
        .set_size(LogicalSize::new(shot.width, shot.height));
    window
        .global::<Theme>()
        .set_scheme(if shot.dark { 2 } else { 1 });
    window.set_devices_open(matches!(shot.scene, Scene::Devices));
    window.set_settings_open(matches!(shot.scene, Scene::Settings));
    let quit = matches!(shot.scene, Scene::Quit);
    window.set_quit_open(quit);
    window.set_quit_question("2 transfers are running. Quitting stops them.".into());
    window.set_notice(if quit {
        "Sluice could not use the relay in your settings, https://relay.example.com (no address \
         found). Until you change it in Settings, it reaches other computers through n0's \
         public relays."
            .into()
    } else {
        SharedString::new()
    });

    let send = window.global::<SendState>();
    let receive = window.global::<ReceiveState>();
    let transfers = window.global::<TransfersState>();
    send.set_targets(strings(&["Anyone with the link", "Studio desktop"]));
    send.set_target(0);
    let busy = !matches!(shot.scene, Scene::Empty);
    let link = format!("{}{TICKET}", crate::links::SHARE_PAGE);
    send.set_stage(if busy {
        SendStage::Ready
    } else {
        SendStage::Idle
    });
    send.set_link(link.as_str().into());
    send.set_qr(crate::qr::image(&link));
    receive.set_text(if busy {
        TICKET.into()
    } else {
        SharedString::new()
    });
    receive.set_stage(if busy {
        ReceiveStage::Offer
    } else {
        ReceiveStage::Empty
    });
    receive.set_title("Field recordings".into());
    receive.set_sum("214 files, 18 GB".into());
    receive.set_items(strings(&[]));
    receive.set_save_to("C:\\Users\\you\\Downloads\\Sluice".into());
    let rows: Vec<TransferRow> = if busy { sample_rows() } else { Vec::new() };
    transfers.set_rows(ModelRc::from(Rc::new(VecModel::from(rows))));

    let devices = window.global::<DevicesState>();
    devices.set_loaded(true);
    devices.set_targets(ModelRc::from(Rc::new(VecModel::from(vec![DeviceRow {
        id: "a".into(),
        name: "Studio desktop".into(),
        meta: "paired 2 Dec 2026".into(),
    }]))));
    devices.set_trusted(ModelRc::from(Rc::new(VecModel::from(vec![DeviceRow {
        id: "b".into(),
        name: "Travel laptop".into(),
        meta: "paired 28 Nov 2026".into(),
    }]))));
    devices.set_listening(true);
    devices.set_has_invitation(true);
    devices.set_invite_ticket(TICKET.into());
    devices.set_invite_qr(crate::qr::image(TICKET));
    devices.set_invite_left("Works for 9:41 more, once.".into());

    let settings = window.global::<SettingsState>();
    settings.set_relay(0);
    settings.set_inbox("C:\\Users\\you\\Downloads\\Sluice (Downloads, in a Sluice folder)".into());
    settings.set_keep(0);
    settings.set_ai_available(true);
    settings.set_ai_has_code(true);
    settings.set_ai_can_add_claude(true);
}

fn sample_rows() -> Vec<TransferRow> {
    let row = |id, sending, name: &str, status: &str, level, phase: &str| TransferRow {
        id,
        sending,
        name: name.into(),
        status: status.into(),
        level,
        phase: phase.into(),
        can_stop: phase == "moving" || phase == "waiting",
        can_reveal: phase == "done" && !sending,
        can_retry: phase == "failed",
    };
    vec![
        row(
            4,
            true,
            "launch-plan.pdf",
            "Waiting for the receiver to connect",
            0.0,
            "waiting",
        ),
        row(
            3,
            false,
            "Field recordings",
            "7.9 GB of 18 GB, 212 MB/s, direct connection",
            0.44,
            "moving",
        ),
        row(
            2,
            false,
            "budget-2027.xlsx",
            "Received and verified, 482 KB in 1 s",
            1.0,
            "done",
        ),
        row(
            1,
            false,
            "team-photo.jpg",
            "The sender stopped before the transfer finished",
            0.0,
            "failed",
        ),
    ]
}
