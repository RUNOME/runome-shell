//! Puts the parts of the desktop together and reacts to the user.

pub mod shortcuts;
mod spoken;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use jiff::{ToSpan, ZonedDateTime, civil::Date};
use rlibadwaita::{Accent, ColorScheme, animation::set_reduced_motion};
use rmutter::{
    Actor, Compositor, CursorIcon, Finger, Insets, KeyPress, KeyRepeat, KeyReport, Keysym, LaunchKey, Logical,
    MediaKey, MenuPlace, MouseButton, MousePreferences, Picture, PicturePart, Preferences, Rectangle, ScreenMode,
    ScreenPreference, ScreenSide, ScreenTurn, Shell, ShellAction, Swipe, SwipeAxis, Texture, TitleBar,
    TouchpadPreferences, TypedText, WindowId,
};
use rtk::{
    IconLoader, Point, Rect, Size,
    apps::{App, AppSystem, EntryFiles},
    file_apps::FileApps,
    folders::data_folders,
    reader::Reader,
};
use runome_settings_daemon::{
    AppFolder, Settings,
    client::{
        SettingsLink,
        awake::AwakeState,
        search::{SearchProvider, chosen_providers, installed_providers},
        wifi::Network,
    },
    screens::{ScreenSettings, Side, Turn},
    settings::{MAX_POINTER_SPEED, layout_parts},
};
use tracing::{debug, error, warn};
use zeroize::Zeroizing;

use self::shortcuts::{DOUBLE_PRESS_TIME, ShortcutState, layout_letters, way_of};
use crate::{
    agenda::Agenda,
    app_grid::{self, DraggedApp, GridItem},
    background::{Background, Chosen},
    bindings::bindings,
    context_menu::{Anchor, ContextMenu, MENU_ORIGIN, MenuCommand},
    dash::{Dash, DashContext, DashStyle, Edge, Presence},
    devices::{Devices, players::PlayerCommand},
    dialog_parts::SHADE_OPACITY,
    end_dialog::{EndDialog, EndDialogPicture},
    entry_dialog::{Answer, EntryDialog, EventDialog},
    fading::Fading,
    favorites,
    focus::{self, Way},
    key_monitor::KeyMonitor,
    layout::{PANEL_HEIGHT, stage, to_rect},
    level_popup::{LevelContent, LevelPopup, PopupDetail},
    lock_screen::{LockScreen, LockedUser, Surroundings},
    login::{LoginEvent, LoginWatch},
    menus::{CalendarContent, Menu, Menus, first_shown_day, message_area},
    night::Night,
    notifications::{
        self, Cards, CloseReason, DEFAULT_ACTION, ListView, Notification, NotificationEvent, NotificationServer,
        RECORDING_ID, SCREENSHOT_ID, SHOW_IN_FILES, Tray,
    },
    overview::{Overview, OverviewContext, SETTINGS_APP},
    painter::{Cached, Look, Painter},
    panel::{ClockStyle, Notice, Panel, PanelContent, clock_text},
    permission::Permissions,
    portraits::Portraits,
    recording::{self, Recorder},
    run_dialog::{EarlierCommands, RunDialog},
    scene::Scene,
    screen_keyboard::{self, Need, Presser, ScreenKeyboard},
    screenshot::{self, Screenshots},
    search::Search,
    session::{Ending, SessionLink, has_other_users},
    sharing::Sharing,
    status::Status,
    stuck_dialog::StuckDialog,
    swipe::{Moved, SwipeState},
    switcher::{Choice, ItemPicture, Switcher, SwitcherItem},
    system_menu::{self, RowAction, Switches, SystemContent, SystemMenu, Ways, slider_level},
    targets::{SettingsPage, SliderKind, SubMenu, Target, Targets},
    title_bars::TitleBars,
    unlock::Unlocker,
    until_next_minute,
    wellbeing::{UserState, Wellbeing},
};

/// Tells how to get back the keys that a program took.
const SHORTCUTS_GIVEN: LevelContent = LevelContent {
    symbol: "input-keyboard-symbolic",
    detail: PopupDetail::Text("Press Super + Escape to use the desktop’s shortcuts"),
};
/// The room that the menu of the clock leaves free at the bottom of the screen.
const CALENDAR_MARGIN: f32 = 12.0;

/// The kind of text on the clipboard.
const COPIED_TEXT: &str = "text/plain;charset=utf-8";
/// How often the battery and network are read.
const STATUS_INTERVAL: Duration = Duration::from_secs(10);
/// How long the shown second is right at most.
const UNTIL_NEXT_SECOND: Duration = Duration::from_secs(1);
/// How far the pointer moves with the button down before it takes an application along.
const DRAG_DISTANCE: f32 = 10.0;
/// How much one press of a key changes the volume or brightness.
const LEVEL_STEP: f32 = 0.05;
/// How much a press changes the volume while Shift is held.
const PRECISE_LEVEL_STEP: f32 = 0.02;
/// Keyboards have only a few steps of brightness.
const KEYBOARD_LIGHT_STEP: f32 = 0.34;

/// What this shell is in charge of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Role {
    /// Whether the session program started this shell.
    pub is_in_session: bool,
    /// Whether this is the desktop of the computer and not a window on another one.
    pub owns_screen: bool,
}

pub struct RunomeShell {
    painter: Painter,
    apps: AppSystem,
    app_files: EntryFiles,
    /// Whether the overview was open at the last frame.
    was_overview_open: bool,
    background: Background,
    panel: Panel,
    menus: Menus,
    system_menu: SystemMenu,
    /// None when the threads for the devices could not start.
    devices: Option<Devices>,
    level_popup: LevelPopup,
    overview: Overview,
    dash: Dash,
    other_screens: Vec<OtherScreen>,
    /// The menu of a right click.
    context_menu: Option<ContextMenu>,
    entry_dialog: Option<EntryDialog>,
    stuck_dialog: Option<StuckDialog>,
    /// The calendars and the weather, which the login screen does without.
    agenda: Option<Agenda>,
    earlier_commands: EarlierCommands,
    switcher: Switcher,
    shortcuts: ShortcutState,
    snap_preview: Cached<(Look, Size)>,
    title_bars: TitleBars,
    targets: Targets,
    hovered: Option<Target>,
    pressed: Option<Target>,
    /// Where the left button went down on something that may be dragged.
    grabbed_at: Option<Point>,
    /// The view that follows fingers now.
    swipe: Option<SwipeState>,
    menu: Option<Menu>,
    menu_fading: Fading<Menu>,
    context_menu_fading: Fading<Anchor>,
    question_fading: Fading<()>,
    /// The list that is open inside of the system menu.
    sub_menu: Option<SubMenu>,
    /// The question that waits for an answer.
    dialog: Option<EndDialog>,
    dialog_picture: EndDialogPicture,
    /// None when another program asks for passwords.
    permissions: Option<Permissions>,
    /// None when its thread could not start.
    sharing: Option<Sharing>,
    role: Role,
    /// None when its thread could not start, and the defaults apply.
    settings_link: Option<SettingsLink>,
    /// Asks applications for results in a session.
    search: Option<Search>,
    wellbeing: Wellbeing,
    screenshots: Screenshots,
    recorder: Recorder,
    /// The files that messages are about, by the number of the message.
    saved_files: HashMap<u32, PathBuf>,
    keyboard: ScreenKeyboard,
    /// Where the pointer was last seen.
    pointer: Point,
    /// None before the desktop started.
    reader: Option<Reader>,
    /// None when its thread could not start.
    key_monitor: Option<KeyMonitor>,
    /// Whether the computer sleeps already because nobody used it.
    has_suspended: bool,
    /// Whether a wallpaper was given at the start, which wins over the setting.
    has_own_wallpaper: bool,
    /// Shown while the desktop is locked.
    lock_screen: Option<LockScreen>,
    /// None when passwords cannot be checked, so the desktop never locks.
    unlocker: Option<Unlocker>,
    login: Option<LoginWatch>,
    session: Option<SessionLink>,
    notices: Option<NotificationServer>,
    tray: Tray,
    cards: Cards,
    list_view: ListView,
    /// A program to start with the desktop.
    program: Vec<String>,
    clock_style: ClockStyle,
    has_hot_corner: bool,
    has_battery_percentage: bool,
    /// Whether the pointer is in the corner that opened the overview.
    is_in_corner: bool,
    /// When the button in the top left corner was clicked last.
    corner_clicked_at: Option<Instant>,
    night: Night,
    /// Any day of the month the calendar shows.
    month: Date,
    status: Status,
    status_read: Instant,
    screen: Size,
    /// Wheel movement that did not add up to a notch yet.
    scroll_rest: f64,
    /// The moment the last frame shows.
    painted_at: Instant,
}

/// Returns the command of the chosen input method, or nothing when it is not installed.
fn input_method_command(id: &str) -> Vec<String> {
    if id.is_empty() {
        return Vec::new();
    }
    let installed = AppSystem::load_all();
    let chosen = installed.apps().iter().find(|app| app.id == id && app.is_input_method);
    if chosen.is_none() {
        warn!(id, "The chosen input method is not installed");
    }
    chosen.map(App::command).unwrap_or_default()
}

/// Returns the program that plays a sound of the usual sound theme, or nothing when the sound is not installed.
fn command_to_play(name: &str) -> Option<Vec<String>> {
    const PLAYER: &str = "pw-play";
    let file = Path::new("sounds/freedesktop/stereo").join(name).with_extension("oga");
    let file = data_folders()
        .into_iter()
        .map(|folder| folder.join(&file))
        .find(|file| file.is_file())?;
    Some(vec![PLAYER.to_owned(), file.to_string_lossy().into_owned()])
}

/// Returns the command that shows a file in its folder.
fn command_to_show(file: &Path) -> Vec<String> {
    ["rnautilus", "--select", &file.to_string_lossy()]
        .map(str::to_owned)
        .into()
}

/// Returns the command of the usual application for a file, or shows it in its folder when there is none.
fn command_to_open(file: &Path) -> Vec<String> {
    let apps = FileApps::load();
    let kind = apps.kind_of(file);
    let app = apps.for_kind(&kind).first().copied();
    let command = app.and_then(|app| app.commands_for(&[file.to_owned()]).pop());
    let words = command.and_then(|words| words.into_iter().map(|word| word.into_string().ok()).collect());
    words.unwrap_or_else(|| command_to_show(file))
}

fn screen_preference(chosen: &ScreenSettings) -> ScreenPreference {
    ScreenPreference {
        name: chosen.name.clone(),
        is_main: chosen.is_main,
        is_off: chosen.is_off,
        side: match chosen.side {
            Side::Left => ScreenSide::Left,
            Side::Right => ScreenSide::Right,
            Side::Above => ScreenSide::Above,
            Side::Below => ScreenSide::Below,
        },
        turn: match chosen.turn {
            Turn::None => ScreenTurn::None,
            Turn::Left => ScreenTurn::Left,
            Turn::Right => ScreenTurn::Right,
            Turn::UpsideDown => ScreenTurn::UpsideDown,
        },
        mode: chosen.mode.map(|mode| ScreenMode {
            width_px: mode.width_px,
            height_px: mode.height_px,
            refresh_mhz: mode.refresh_mhz,
        }),
        scale: chosen.scale(),
        has_fixed_refresh: chosen.has_fixed_refresh,
    }
}

/// Turns a speed of the settings into one from -1 to 1.
fn speed_share(speed: i32) -> f64 {
    f64::from(speed) / f64::from(MAX_POINTER_SPEED)
}

/// Returns the accent of the settings the way the widgets know it.
pub fn accent_of(settings: &Settings) -> Accent {
    let [red, green, blue] = settings.accent.channels();
    Accent::Other(rtk::Color::from_rgb(u32::from_be_bytes([0, red, green, blue])))
}

/// Returns what the compositor needs to know of the settings.
fn preferences(settings: &Settings) -> Preferences {
    let (layout, variant) = layout_parts(&settings.keyboard_layout).unwrap_or_default();
    Preferences {
        scale: settings.scale(),
        mouse: MousePreferences {
            speed: speed_share(settings.pointer_speed),
            has_acceleration: settings.has_mouse_acceleration,
            has_natural_scrolling: settings.has_mouse_natural_scrolling,
        },
        touchpad: TouchpadPreferences {
            is_on: settings.is_touchpad_on,
            is_off_with_mouse: settings.is_touchpad_off_with_mouse,
            is_off_while_typing: settings.is_touchpad_off_while_typing,
            speed: speed_share(settings.touchpad_speed),
            has_natural_scrolling: settings.has_natural_scrolling,
            has_edge_scrolling: settings.has_edge_scrolling,
            has_tap_to_click: settings.has_tap_to_click,
            has_corner_click: settings.has_corner_click,
        },
        is_left_handed: settings.is_left_handed,
        key_repeat: settings.has_key_repeat.then(|| KeyRepeat {
            delay: Duration::from_millis(settings.key_repeat_delay_ms.into()),
            interval: Duration::from_millis(settings.key_repeat_interval_ms.into()),
        }),
        has_active_edges: settings.has_active_edges,
        tiles_windows: settings.tiles_windows,
        keyboard_layout: (layout.to_owned(), variant.to_owned()),
        input_method: input_method_command(&settings.input_method),
        screens: settings.screens.iter().map(screen_preference).collect(),
        is_mirroring: settings.is_mirroring,
        bindings: bindings(settings),
    }
}

/// What is on a screen without the panel.
struct OtherScreen {
    area: Rect,
    dash: Dash,
    targets: Targets,
}

impl RunomeShell {
    pub fn new(wallpaper: Option<&Path>, program: Vec<String>, role: Role) -> Self {
        Self {
            painted_at: Instant::now(),
            painter: Painter::new(),
            app_files: EntryFiles::find(),
            apps: AppSystem::load(),
            was_overview_open: false,
            background: Background::new(wallpaper.map_or(Chosen::Standard, |file| Chosen::Picture(file.to_owned()))),
            panel: Panel::default(),
            menus: Menus::default(),
            system_menu: SystemMenu::default(),
            devices: None,
            level_popup: LevelPopup::new(),
            overview: Overview::new(),
            dash: Dash::new(),
            other_screens: Vec::new(),
            clock_style: ClockStyle::default(),
            has_hot_corner: false,
            has_battery_percentage: false,
            is_in_corner: false,
            corner_clicked_at: None,
            night: Night::default(),
            context_menu: None,
            entry_dialog: None,
            stuck_dialog: None,
            agenda: None,
            earlier_commands: EarlierCommands::default(),
            switcher: Switcher::default(),
            shortcuts: ShortcutState::default(),
            snap_preview: Cached::default(),
            title_bars: TitleBars::default(),
            targets: Targets::default(),
            hovered: None,
            pressed: None,
            grabbed_at: None,
            swipe: None,
            menu: None,
            menu_fading: Fading::default(),
            context_menu_fading: Fading::default(),
            question_fading: Fading::default(),
            sub_menu: None,
            dialog: None,
            dialog_picture: EndDialogPicture::default(),
            permissions: None,
            sharing: None,
            role,
            settings_link: None,
            search: None,
            wellbeing: Wellbeing::new(data_folders().into_iter().next()),
            screenshots: Screenshots::new(),
            recorder: Recorder::default(),
            saved_files: HashMap::new(),
            keyboard: ScreenKeyboard::default(),
            pointer: Point::default(),
            reader: None,
            key_monitor: None,
            has_suspended: false,
            has_own_wallpaper: wallpaper.is_some(),
            lock_screen: None,
            unlocker: Unlocker::find(),
            login: None,
            session: None,
            notices: None,
            tray: Tray::new(),
            cards: Cards::default(),
            list_view: ListView::default(),
            program,
            month: ZonedDateTime::now().date(),
            status: Status::read(),
            status_read: Instant::now(),
            screen: Size::default(),
            scroll_rest: 0.0,
        }
    }

    /// Lists the symbols that say how the computer is.
    fn panel_symbols(&self) -> Vec<String> {
        let mut symbols = vec![self.status.network.symbol().to_owned()];
        if let Some(devices) = &self.devices {
            if !devices.bluetooth.state().connected().is_empty() {
                symbols.push("bluetooth-active-symbolic".to_owned());
            }
            let speaker = devices.sound.state().speaker;
            symbols.extend(speaker.map(|speaker| speaker.symbol().to_owned()));
        }
        symbols.extend(self.status.battery.map(|battery| battery.symbol()));
        symbols.push("system-shutdown-symbolic".to_owned());
        symbols
    }

    fn system_content(&self) -> SystemContent {
        let devices = self.devices.as_ref();
        let has_settings = self.apps.position(SETTINGS_APP).is_some();
        SystemContent {
            look: self.painter.look,
            battery: self.status.battery,
            hovered: self.hovered.filter(|target| target.is_in_menu()),
            has_buttons: true,
            can_capture: true,
            can_lock: self.unlocker.is_some(),
            has_settings,
            sliders: devices.map(system_menu::sliders).unwrap_or_default(),
            tiles: system_menu::tiles(devices, Some(self.switches())),
            list: self
                .sub_menu
                .and_then(|kind| system_menu::list(kind, devices, self.ways_to_leave(), has_settings)),
        }
    }

    /// Returns which ways to leave the desktop offers.
    fn ways_to_leave(&self) -> Ways {
        match &self.session {
            Some(_) if has_other_users() => Ways::Shared,
            Some(_) => Ways::All,
            None => Ways::LogOut,
        }
    }

    fn switches(&self) -> Switches {
        let settings = self.settings_link.as_ref().map(|link| link.settings());
        Switches {
            scheme: self.painter.look.scheme,
            has_night_light: settings.is_some_and(|settings| settings.has_night_light),
            is_rotation_locked: settings.is_some_and(|settings| settings.is_rotation_locked),
            tiles_windows: settings.is_some_and(|settings| settings.tiles_windows),
            is_do_not_disturb: self.tray.is_do_not_disturb,
        }
    }

    /// Moves a slider to the pointer.
    fn drag_slider(&mut self, slider: SliderKind, position: Point) {
        if let Some(track) = self.targets.area(Target::Slider(slider)) {
            self.set_slider(slider, slider_level(track, position.x));
        }
    }

    fn set_slider(&mut self, slider: SliderKind, level: f32) {
        if let Some(devices) = &mut self.devices {
            devices.set_slider(slider, level);
        }
    }

    fn change_volume(&mut self, change: f32) {
        if let Some(devices) = &mut self.devices
            && let Some(speaker) = devices.sound.state().speaker
        {
            devices.sound.set_volume(speaker.volume + change);
        }
    }

    fn change_brightness(&mut self, change: f32) {
        if let Some(devices) = &mut self.devices {
            devices.brightness.read();
            if let Some(level) = devices.brightness.level() {
                devices.brightness.set(level + change);
            }
        }
    }

    /// Goes to the next quarter of the brightness, and from the brightest to the darkest.
    fn cycle_brightness(&mut self) {
        const LEVELS: f32 = 4.0;
        if let Some(devices) = &mut self.devices {
            devices.brightness.read();
            if let Some(level) = devices.brightness.level() {
                let next = (level * LEVELS + LEVEL_STEP).floor() + 1.0;
                let is_past_end = next > LEVELS;
                devices
                    .brightness
                    .set(if is_past_end { LEVEL_STEP } else { next / LEVELS });
            }
        }
    }

    fn show_battery(&mut self) {
        const FULL_PERCENT: f32 = 100.0;
        if let Some(battery) = self.status.battery {
            let content = LevelContent {
                symbol: "battery-symbolic",
                detail: PopupDetail::Level(battery.percent as f32 / FULL_PERCENT),
            };
            self.level_popup.show(content, Instant::now());
        }
    }

    fn change_keyboard_light(&mut self, change: f32) {
        if let Some(devices) = &mut self.devices {
            devices.keyboard_light.read();
            if let Some(level) = devices.keyboard_light.level() {
                devices.keyboard_light.set(level + change);
            }
        }
    }

    /// Switches the touchpad on or off, or to the other state when none is given.
    fn switch_touchpad(&mut self, is_on: Option<bool>) {
        if let Some(link) = &mut self.settings_link {
            link.change(|settings| settings.is_touchpad_on = is_on.unwrap_or(!settings.is_touchpad_on));
        }
    }

    /// Returns what a popup shows after a key, or nothing when the computer lacks the device.
    fn level_after(&self, key: MediaKey) -> Option<LevelContent> {
        let devices = self.devices.as_ref()?;
        match key {
            MediaKey::VolumeUp
            | MediaKey::VolumeDown
            | MediaKey::PreciseVolumeUp
            | MediaKey::PreciseVolumeDown
            | MediaKey::Mute => devices.sound.state().speaker.map(|speaker| LevelContent {
                symbol: speaker.symbol(),
                detail: PopupDetail::Level(if speaker.is_muted { 0.0 } else { speaker.volume }),
            }),
            MediaKey::MicrophoneMute => devices.sound.state().microphone.map(|microphone| LevelContent {
                symbol: if microphone.is_muted {
                    "microphone-disabled-symbolic"
                } else {
                    "microphone-sensitivity-high-symbolic"
                },
                detail: PopupDetail::Nothing,
            }),
            MediaKey::BrightnessUp | MediaKey::BrightnessDown | MediaKey::BrightnessCycle => {
                devices.brightness.level().map(|level| LevelContent {
                    symbol: "display-brightness-symbolic",
                    detail: PopupDetail::Level(level),
                })
            }
            MediaKey::KeyboardLightUp | MediaKey::KeyboardLightDown | MediaKey::KeyboardLight => {
                devices.keyboard_light.level().map(|level| LevelContent {
                    symbol: "keyboard-brightness-symbolic",
                    detail: PopupDetail::Level(level),
                })
            }
            MediaKey::Touchpad | MediaKey::TouchpadOn | MediaKey::TouchpadOff => Some(LevelContent {
                symbol: if self.settings_link.as_ref()?.settings().is_touchpad_on {
                    "input-touchpad-symbolic"
                } else {
                    "touchpad-disabled-symbolic"
                },
                detail: PopupDetail::Nothing,
            }),
            MediaKey::PlayPause
            | MediaKey::NextTrack
            | MediaKey::PreviousTrack
            | MediaKey::Stop
            | MediaKey::Rewind
            | MediaKey::FastForward
            | MediaKey::RepeatTracks
            | MediaKey::ShuffleTracks
            | MediaKey::Battery => None,
        }
    }

    fn send_to_player(&self, command: PlayerCommand) {
        if let Some(devices) = &self.devices {
            devices.players.send(command);
        }
    }

    fn media_key(&mut self, key: MediaKey) {
        match key {
            MediaKey::VolumeUp => self.change_volume(LEVEL_STEP),
            MediaKey::VolumeDown => self.change_volume(-LEVEL_STEP),
            MediaKey::PreciseVolumeUp => self.change_volume(PRECISE_LEVEL_STEP),
            MediaKey::PreciseVolumeDown => self.change_volume(-PRECISE_LEVEL_STEP),
            MediaKey::Mute => {
                if let Some(devices) = &mut self.devices {
                    devices.sound.toggle_speaker();
                }
            }
            MediaKey::MicrophoneMute => {
                if let Some(devices) = &mut self.devices {
                    devices.sound.toggle_microphone();
                }
            }
            MediaKey::BrightnessUp => self.change_brightness(LEVEL_STEP),
            MediaKey::BrightnessDown => self.change_brightness(-LEVEL_STEP),
            MediaKey::BrightnessCycle => self.cycle_brightness(),
            MediaKey::KeyboardLightUp => self.change_keyboard_light(KEYBOARD_LIGHT_STEP),
            MediaKey::KeyboardLightDown => self.change_keyboard_light(-KEYBOARD_LIGHT_STEP),
            MediaKey::KeyboardLight => {
                if let Some(devices) = &mut self.devices {
                    devices.keyboard_light.read();
                    devices.keyboard_light.toggle();
                }
            }
            MediaKey::Touchpad => self.switch_touchpad(None),
            MediaKey::TouchpadOn => self.switch_touchpad(Some(true)),
            MediaKey::TouchpadOff => self.switch_touchpad(Some(false)),
            MediaKey::PlayPause => self.send_to_player(PlayerCommand::PlayPause),
            MediaKey::NextTrack => self.send_to_player(PlayerCommand::Next),
            MediaKey::PreviousTrack => self.send_to_player(PlayerCommand::Previous),
            MediaKey::Stop => self.send_to_player(PlayerCommand::Stop),
            MediaKey::Rewind => self.send_to_player(PlayerCommand::Rewind),
            MediaKey::FastForward => self.send_to_player(PlayerCommand::FastForward),
            MediaKey::RepeatTracks => self.send_to_player(PlayerCommand::Repeat),
            MediaKey::ShuffleTracks => self.send_to_player(PlayerCommand::Shuffle),
            MediaKey::Battery => self.show_battery(),
        }
        if let Some(level) = self.level_after(key) {
            self.level_popup.show(level, Instant::now());
        }
    }

    /// Reacts to a click on a tile for a device.
    fn toggle_device(&mut self, target: Target) {
        if let Some(devices) = &mut self.devices {
            devices.toggle(target);
        }
    }

    /// Opens a list inside of the system menu, or closes the one that is open.
    fn open_list(&mut self, compositor: &Compositor, list: Option<SubMenu>) {
        self.sub_menu = list;
        let Some(devices) = &mut self.devices else {
            return;
        };
        devices.follow_networks((list == Some(SubMenu::Wireless)).then(|| compositor.waker()));
    }

    /// Does what a row of the open list says.
    fn choose_in_list(&mut self, compositor: &mut Compositor, row: usize) {
        let Some(choice) = self.system_menu.action(row).cloned() else {
            return;
        };
        match choice {
            RowAction::Suspend => {
                self.menu = None;
                self.sleep();
            }
            RowAction::SwitchUser => {
                self.menu = None;
                self.switch_user(compositor);
            }
            RowAction::Leave(ending) => self.ask_to_leave(ending),
            RowAction::Settings(page) => self.open_settings_page(compositor, page),
            RowAction::Network(network) => self.join_network(compositor, network),
            other => {
                if let Some(devices) = &mut self.devices {
                    system_menu::use_device(other, devices);
                }
            }
        }
    }

    fn join_network(&mut self, compositor: &mut Compositor, network: Network) {
        let name = network.name.clone();
        let is_done = self
            .devices
            .as_mut()
            .is_some_and(|devices| devices.switch_network(network));
        if !is_done {
            // The settings ask for the password.
            let page = SettingsPage::Wireless.argument().to_owned();
            self.open_settings_with(compositor, [page, name]);
        }
    }

    /// Changes the style at once and asks the settings to remember it.
    fn toggle_scheme(&mut self) {
        let scheme = self.painter.look.scheme.toggled();
        self.painter.look.scheme = scheme;
        if let Some(link) = &mut self.settings_link {
            link.change(|settings| settings.is_dark = scheme == ColorScheme::Dark);
        }
    }

    fn toggle_do_not_disturb(&mut self) {
        let is_on = !self.tray.is_do_not_disturb;
        self.tray.is_do_not_disturb = is_on;
        if let Some(link) = &mut self.settings_link {
            link.change(|settings| settings.is_do_not_disturb = is_on);
        }
    }

    /// Reads the applications again when the overview opens and some were installed or removed.
    fn follow_apps(&mut self) {
        let is_open = self.overview.is_open();
        let was_open = std::mem::replace(&mut self.was_overview_open, is_open);
        if !is_open || was_open {
            return;
        }
        let files = EntryFiles::find();
        if files == self.app_files {
            return;
        }
        self.app_files = files;
        self.apps = AppSystem::load();
        self.painter.icons = IconLoader::new();
        self.overview.forget_apps();
        self.dash.forget_apps();
        self.other_screens.clear();
        self.context_menu = None;
        self.hovered = None;
        self.pressed = None;
    }

    fn follow_settings(&mut self, compositor: &mut Compositor) {
        let Some(link) = &mut self.settings_link else {
            return;
        };
        if !link.has_changed() {
            return;
        }
        let settings = link.settings();
        self.painter.look.scheme = if settings.is_dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        };
        self.painter.look.accent = accent_of(settings);
        self.has_battery_percentage = settings.has_battery_percentage;
        self.tray.is_do_not_disturb = settings.is_do_not_disturb;
        self.has_hot_corner = settings.has_hot_corner;
        self.clock_style = ClockStyle {
            is_24h: settings.is_clock_24h,
            has_weekday: settings.has_clock_weekday,
            has_seconds: settings.has_clock_seconds,
        };
        set_reduced_motion(settings.has_reduced_motion);
        if !self.has_own_wallpaper {
            self.background.show(settings.background().into());
        }
        let dash = DashStyle::new(settings);
        self.dash.set_style(dash);
        self.dash
            .set_pins(settings.has_own_pins.then(|| settings.pinned_apps.clone()));
        self.overview.dash = dash;
        self.overview.grid.set_folders(settings.app_folders.clone());
        compositor.set_preferences(preferences(settings));
    }

    /// Gives the screens warm colors in the evening and takes them away in the morning.
    fn follow_night(&mut self, compositor: &mut Compositor, clock: &ZonedDateTime) {
        let hour = u8::try_from(clock.hour()).unwrap_or_default();
        let link = self.settings_link.as_ref();
        compositor.set_warmth(link.and_then(|link| self.night.warmth(link.settings(), hour)));
    }

    /// Opens the overview when the pointer arrives in the top left corner.
    fn follow_corner(&mut self, compositor: &Compositor, position: Point) {
        const CORNER_SIZE: f32 = 2.0;
        let was_in_corner = self.is_in_corner;
        self.is_in_corner = Rect::new(0.0, 0.0, CORNER_SIZE, CORNER_SIZE).contains(position);
        let may_open = self.has_hot_corner && self.pressed.is_none() && !compositor.has_fullscreen_window();
        if self.is_in_corner && !was_in_corner && may_open && !self.has_dialog() {
            self.toggle_overview(stage::WINDOWS);
        }
    }

    /// Returns the screen without the panel that has a position.
    fn other_screen_at(&mut self, position: Point) -> Option<&mut OtherScreen> {
        self.other_screens
            .iter_mut()
            .find(|screen| screen.area.contains(position))
    }

    /// Returns the parts of the desktop on the screen with a position.
    fn targets_at(&self, position: Point) -> &Targets {
        let elsewhere = self.other_screens.iter().find(|screen| screen.area.contains(position));
        elsewhere.map_or(&self.targets, |screen| &screen.targets)
    }

    fn target_at(&self, position: Point) -> Option<Target> {
        self.targets_at(position).at(position)
    }

    /// Returns the space that a dash takes which is always on the screen.
    fn dash_insets(&self) -> Insets {
        let mut insets = Insets::default();
        let style = self.dash.style();
        if style.presence == Presence::Always {
            let depth = style.depth() as i32;
            match style.edge {
                Edge::Left => insets.left = depth,
                Edge::Right => insets.right = depth,
                Edge::Bottom => insets.bottom = depth,
            }
        }
        insets
    }

    /// Returns whether the screens without the panel show the dash.
    fn has_dash_elsewhere(&self) -> bool {
        let style = self.dash.style();
        style.is_on_all_screens && style.presence != Presence::InOverview
    }

    /// Returns what a screen without the panel had before, or a new one.
    fn take_other_screen(&mut self, area: Rect) -> OtherScreen {
        let known = self.other_screens.iter().position(|screen| screen.area == area);
        let mut screen = known.map_or_else(
            || OtherScreen {
                area,
                dash: Dash::new(),
                targets: Targets::default(),
            },
            |index| self.other_screens.swap_remove(index),
        );
        screen.dash.follow(&self.dash);
        screen
    }

    /// Lets a hidden dash on a screen without the panel come when the pointer asks for it.
    fn call_dash_elsewhere(&mut self, compositor: &Compositor, position: Point) -> bool {
        let is_covered = compositor
            .screens_for_shell()
            .into_iter()
            .any(|screen| to_rect(screen).contains(position) && compositor.is_covered(screen));
        if is_covered || !self.has_dash_elsewhere() {
            return false;
        }
        self.other_screen_at(position).is_some_and(|screen| {
            let inside = Point::new(position.x - screen.area.x, position.y - screen.area.y);
            screen.dash.pointer_moved(inside, screen.area.size())
        })
    }

    /// Returns whether a position is on a screen without the panel.
    fn is_elsewhere(&self, position: Point) -> bool {
        !Rect::from_size(self.screen).contains(position)
    }

    fn start_picture(&mut self, compositor: &mut Compositor, part: PicturePart) {
        if self.lock_screen.is_some() {
            return;
        }
        match part {
            PicturePart::Chosen => self.screenshots.ask(compositor, self.pointer, false),
            PicturePart::Screen => self.screenshots.take_screen(compositor, self.pointer),
            PicturePart::ActiveWindow => match compositor.focused_window() {
                Some(window) => self.screenshots.take_window(compositor, window),
                None => self.screenshots.take_screen(compositor, self.pointer),
            },
        }
    }

    /// Copies a picture that was saved and tells the user about it.
    fn follow_pictures(&mut self, compositor: &mut Compositor, now: Instant) {
        while let Some(mut result) = self.screenshots.saved() {
            if let Ok(saved) = &result {
                compositor.copy("image/png", saved.png.clone());
                self.saved_files.insert(SCREENSHOT_ID, saved.file.clone());
            }
            for old in self.tray.add(screenshot::notification(&mut result), now) {
                self.report_closed(old, CloseReason::Expired);
            }
        }
    }

    /// Starts and finishes videos and tells the user where they are.
    fn follow_recording(&mut self, compositor: &mut Compositor, now: Instant) {
        let waker = compositor.waker();
        let started = self
            .screenshots
            .take_video()
            .map(|wish| self.recorder.start(compositor, wish, Arc::new(move || waker.wake())));
        let result = match started {
            Some(Err(error)) => Some(Err(error)),
            _ => self.recorder.follow(compositor),
        };
        let Some(result) = result else {
            return;
        };
        if let Ok(file) = &result {
            self.saved_files.insert(RECORDING_ID, file.clone());
        }
        for old in self.tray.add(recording::notification(&result), now) {
            self.report_closed(old, CloseReason::Expired);
        }
    }

    fn record_screen(&mut self, compositor: &mut Compositor) {
        if self.recorder.length(Instant::now()).is_some() {
            self.recorder.stop();
        } else if self.lock_screen.is_none() {
            self.screenshots.ask(compositor, self.pointer, true);
        }
    }

    fn open_settings(&mut self, compositor: &mut Compositor) {
        self.menu = None;
        if let Some(app) = self.apps.position(SETTINGS_APP) {
            self.open_from_dash(compositor, app);
        }
    }

    /// Opens one page of the settings in place of an open settings window.
    fn open_settings_page(&mut self, compositor: &mut Compositor, page: SettingsPage) {
        self.open_settings_with(compositor, [page.argument().to_owned()]);
    }

    fn open_settings_with(&mut self, compositor: &mut Compositor, arguments: impl IntoIterator<Item = String>) {
        self.menu = None;
        let Some(app) = self.apps.position(SETTINGS_APP) else {
            return;
        };
        if let Some(old) = self.last_window(compositor, app) {
            compositor.close_window(old);
        }
        let mut command = self.apps.apps()[app].command();
        command.extend(arguments);
        compositor.launch(&command);
        self.overview.hide();
    }

    /// Returns the time until the screen locks by itself, or nothing when it does not.
    fn until_lock(&self, compositor: &Compositor) -> Option<Duration> {
        let may_lock = self.role.owns_screen && self.lock_screen.is_none() && self.unlocker.is_some();
        let settings = self.settings_link.as_ref()?.settings();
        let lock_after = settings.lock_after().filter(|_| may_lock)?;
        Some(lock_after.saturating_sub(compositor.idle_time()))
    }

    fn is_on_battery(&self) -> bool {
        self.status.battery.is_some_and(|battery| battery.is_discharging)
    }

    /// Returns the time until the computer sleeps by itself, or nothing when it does not.
    fn until_suspend(&self, compositor: &Compositor) -> Option<Duration> {
        let is_prevented = self.awake_wishes().prevents_sleep;
        let may_suspend = self.role.owns_screen && self.session.is_some() && !self.has_suspended && !is_prevented;
        let settings = self.settings_link.as_ref()?.settings();
        let suspend_after = settings.suspend_after(self.is_on_battery()).filter(|_| may_suspend)?;
        Some(suspend_after.saturating_sub(compositor.idle_time()))
    }

    /// Returns what programs ask for over the session.
    fn awake_wishes(&self) -> AwakeState {
        self.devices
            .as_ref()
            .map_or_else(AwakeState::default, |devices| *devices.awake.state())
    }

    /// Lets the computer sleep once each time nobody uses it for long.
    fn follow_idle_time(&mut self, compositor: &Compositor) {
        if compositor.idle_time() < STATUS_INTERVAL {
            self.has_suspended = false;
        }
        if self.until_suspend(compositor) == Some(Duration::ZERO) && self.session.is_some() {
            self.has_suspended = true;
            self.sleep();
        }
    }

    /// Counts the time at the screen and tells the user when it is time for a break.
    fn follow_wellbeing(&mut self, compositor: &mut Compositor, clock: &ZonedDateTime, now: Instant) {
        let Some(link) = &self.settings_link else {
            return;
        };
        let settings = link.settings();
        let user = UserState {
            now,
            idle: compositor.idle_time(),
            is_locked: self.lock_screen.is_some(),
        };
        let news = self.wellbeing.follow(settings, clock, user);
        compositor.set_gray(self.wellbeing.is_gray(settings, clock));
        let sound = (news.is_break_over && settings.has_break_sounds).then(|| command_to_play("complete"));
        if let Some(command) = sound.flatten() {
            compositor.launch(&command);
        }
        for id in news.outdated {
            self.close_notification(id, CloseReason::Expired);
        }
        for message in news.shown {
            for old in self.tray.add(message, now) {
                self.report_closed(old, CloseReason::Expired);
            }
        }
    }

    fn refresh_status(&mut self, now: Instant) {
        if let Some(devices) = &mut self.devices {
            devices.refresh();
        }
        if now.saturating_duration_since(self.status_read) >= STATUS_INTERVAL {
            self.status = Status::read();
            self.status_read = now;
        }
    }

    /// Returns what the open menu of the clock shows.
    fn calendar_content(&self, clock: &ZonedDateTime) -> CalendarContent {
        let settings = self.settings_link.as_ref().map(|link| link.settings().clone());
        let settings = settings.unwrap_or_default();
        let agenda = self.agenda.as_ref();
        CalendarContent {
            look: self.painter.look,
            today: clock.date(),
            month: self.month,
            selected: agenda.map_or(clock.date(), |agenda| agenda.selected),
            busy_days: agenda.map(|agenda| agenda.busy_days(self.month)).unwrap_or_default(),
            cards: agenda.map(|agenda| agenda.cards(&settings, clock)).unwrap_or_default(),
            room_height: self.screen.height - PANEL_HEIGHT - CALENDAR_MARGIN,
            hovered: self.hovered.filter(|target| {
                matches!(
                    target,
                    Target::PreviousMonth
                        | Target::NextMonth
                        | Target::Today
                        | Target::CalendarDay(_)
                        | Target::AddEvent
                        | Target::RemoveEvent(_)
                        | Target::WorldClocks
                        | Target::Weather
                        | Target::ClearNotifications
                )
            }),
            has_messages: !self.tray.notifications().is_empty(),
        }
    }

    /// Moves the selected day by a month, so that its events are always among those that are known.
    fn show_month_beside(&mut self, is_next: bool) {
        let step = 1.month();
        self.select_day(if is_next {
            self.month.saturating_add(step)
        } else {
            self.month.saturating_sub(step)
        });
    }

    /// Shows the events of a day, and its month when it belongs to another one.
    fn select_day(&mut self, day: Date) {
        self.month = day;
        if let Some(agenda) = &mut self.agenda {
            agenda.selected = day;
        }
    }

    /// Takes in new events and the weather while the menu of the clock is open.
    fn follow_agenda(&mut self) {
        let Some(agenda) = &mut self.agenda else {
            return;
        };
        if let Some(problem) = agenda.refresh() {
            warn!(problem, "The calendar was not changed");
        }
        if self.menu == Some(Menu::Calendar) {
            agenda.follow_month(self.month);
        }
    }

    fn paint_panel(&mut self, compositor: &Compositor, clock: &ZonedDateTime, scene: &mut Scene) {
        let is_overview = self.overview.is_open();
        let content = PanelContent {
            look: self.painter.look,
            width: self.screen.width,
            clock: clock_text(clock, self.clock_style),
            symbols: self.panel_symbols(),
            charge: self
                .status
                .battery
                .filter(|_| self.has_battery_percentage)
                .map(|battery| format!("{}%", battery.percent)),
            workspace_count: compositor.workspaces().count(),
            active_workspace: compositor.workspaces().active(),
            hovered: self.hovered.filter(|target| target.is_on_panel()),
            open: self
                .menu
                .map(Menu::button)
                .or(is_overview.then_some(Target::Activities)),
            is_transparent: is_overview,
            notice: self.notice(),
            is_shared: self.sharing.as_ref().is_some_and(Sharing::is_active),
            recording: self.recorder.length(self.painted_at).map(recording::length_text),
            keyboard: self.keyboard.is_offered().then_some(self.keyboard.is_open()),
            layout: self.layout_letters(),
        };
        let mut front = Scene::default();
        let places = self.panel.paint(content, &mut self.painter, &mut front);
        let (hovered, width) = (self.hovered, self.screen.width);
        let mut opened = Scene::default();
        match self.menu {
            Some(Menu::Calendar) => {
                let content = self.calendar_content(clock);
                let area = message_area(&content, places.clock, width);
                let list = (&self.tray, &self.list_view);
                self.cards
                    .paint_list(list, &self.apps, (area, hovered), &mut self.painter, &mut opened);
                self.menus
                    .paint_calendar(content, places.clock, width, &mut self.painter, &mut opened);
            }
            Some(Menu::System) => {
                let content = self.system_content();
                self.system_menu
                    .paint(content, places.system, width, &mut self.painter, &mut opened);
            }
            None => {}
        }
        let (whole, now) = (Rect::from_size(self.screen), self.painted_at);
        match self.menu {
            Some(menu) => self.menu_fading.show(menu, opened, (whole, MENU_ORIGIN), now, scene),
            None => self.menu_fading.show_leaving(whole, now, scene),
        }
        scene.append(front);
    }

    fn paint_context_menu(&mut self, screen: Rect, scene: &mut Scene) {
        let now = self.painted_at;
        let Some(menu) = self.context_menu.as_mut().filter(|menu| menu.is_on(screen)) else {
            self.context_menu_fading.show_leaving(screen, now, scene);
            return;
        };
        let mut opened = Scene::default();
        menu.paint(screen, self.hovered, &mut self.painter, &mut opened);
        let way = (screen, menu.origin());
        self.context_menu_fading.show(menu.anchor(), opened, way, now, scene);
    }

    /// Draws the question that waits for an answer.
    fn paint_question(&mut self, compositor: &Compositor, room: Size, scene: &mut Scene) {
        let mut opened = Scene::default();
        let shade = self.background.shade();
        if let Some(dialog) = &self.dialog {
            self.dialog_picture
                .paint(dialog, room, self.hovered, &shade, &mut self.painter, &mut opened);
        }
        if let Some(dialog) = &mut self.entry_dialog {
            dialog.paint(room, &shade, &mut self.painter, &mut opened);
        }
        if let Some(dialog) = &mut self.stuck_dialog {
            dialog.paint(room, self.hovered, &shade, &mut self.painter, &mut opened);
        }
        if let Some(permissions) = &mut self.permissions {
            let state = (self.hovered, compositor.is_caps_lock_on());
            permissions.paint(room, state, &shade, &mut self.painter, &mut opened);
        }
        if let Some(sharing) = &mut self.sharing {
            sharing.paint(room, self.hovered, &shade, &mut self.painter, &mut opened);
        }
        let (whole, now) = (Rect::from_size(self.screen), self.painted_at);
        if self.has_dialog() {
            let way = (whole, Point::default());
            self.question_fading.show((), opened, way, now, scene);
        } else {
            self.question_fading.show_leaving(whole, now, scene);
        }
    }

    /// Shows where a dragged window would land.
    fn paint_snap_preview(&mut self, compositor: &Compositor, scene: &mut Scene) {
        const MARGIN: f32 = 6.0;
        const RADIUS: f32 = 16.0;
        const FILL_OPACITY: f32 = 0.2;
        const BORDER_OPACITY: f32 = 0.5;
        let Some(area) = compositor.snap_preview() else {
            return;
        };
        let rect = to_rect(area).inset(MARGIN);
        let painter = &self.painter;
        let texture = self.snap_preview.get((painter.look, rect.size()), |(_, size)| {
            let color = painter.dark_palette().text;
            let mut canvas = painter.canvas(*size);
            let whole = Rect::from_size(*size);
            canvas.fill_rounded(whole, RADIUS, color.with_opacity(FILL_OPACITY));
            canvas.stroke_rounded(whole, RADIUS, 1.0, color.with_opacity(BORDER_OPACITY));
            Texture::new(&canvas)
        });
        scene.picture(&texture, rect, 1.0);
    }

    /// Returns the letters of the keyboard layout when there are several to choose from.
    fn layout_letters(&self) -> Option<String> {
        let settings = self.settings_link.as_ref()?.settings();
        let has_choice = settings.keyboard_layouts.len() > 1;
        has_choice.then(|| layout_letters(&settings.keyboard_layout))
    }

    fn notice(&self) -> Notice {
        if self.tray.is_do_not_disturb {
            Notice::DoNotDisturb
        } else if self.tray.has_unseen() {
            Notice::Unseen
        } else {
            Notice::None
        }
    }

    /// Returns whether the user does not want messages of the program.
    fn is_quiet_app(&self, notification: &Notification) -> bool {
        let quiet = self.settings_link.as_ref().map(|link| &link.settings().quiet_apps);
        let Some(quiet) = quiet.filter(|quiet| !quiet.is_empty()) else {
            return false;
        };
        let by_id = notification.app_id.as_ref().and_then(|id| self.apps.position(id));
        let app = by_id
            .or_else(|| self.apps.of_window(&notification.app_name))
            .or_else(|| self.apps.with_name(&notification.app_name));
        app.is_some_and(|app| quiet.contains(&self.apps.apps()[app].id))
    }

    /// Takes in new messages and decides which one is on the screen.
    fn follow_notifications(&mut self, compositor: &Compositor, now: Instant) {
        while let Some(event) = self.notices.as_ref().and_then(NotificationServer::event) {
            match event {
                NotificationEvent::Shown(notification) if self.is_quiet_app(&notification) => {
                    self.report_closed(notification.id, CloseReason::Expired);
                }
                NotificationEvent::Shown(notification) => {
                    for old in self.tray.add(*notification, now) {
                        self.report_closed(old, CloseReason::Expired);
                    }
                }
                NotificationEvent::ClosedByProgram(id) => self.close_notification(id, CloseReason::ClosedByProgram),
            }
        }
        if self.menu == Some(Menu::Calendar) {
            self.tray.list_seen();
        }
        let around = notifications::Surroundings {
            hovered: self.hovered.and_then(Target::notification),
            is_covered: self.menu.is_some() || self.dialog.is_some() || self.lock_screen.is_some(),
            is_quiet: compositor.has_fullscreen_window(),
        };
        for id in self.tray.update(now, around) {
            self.report_closed(id, CloseReason::Expired);
        }
        self.cards.keep(&self.tray);
    }

    /// Asks about programs that run without a window.
    fn follow_background(&mut self, compositor: &Compositor, now: Instant) {
        let Some(sharing) = &mut self.sharing else {
            return;
        };
        let messages = sharing.follow_background(compositor, &self.apps);
        for id in sharing.background.outdated() {
            self.close_notification(id, CloseReason::ClosedByProgram);
        }
        for message in messages {
            for old in self.tray.add(message, now) {
                self.report_closed(old, CloseReason::Expired);
            }
        }
    }

    fn report_closed(&mut self, id: u32, reason: CloseReason) {
        if let Some(sharing) = &mut self.sharing {
            sharing.background.answer(id, None);
        }
        if let Some(notices) = &self.notices {
            notices.closed(id, reason);
        }
    }

    fn close_notification(&mut self, id: u32, reason: CloseReason) {
        if self.tray.remove(id) {
            self.report_closed(id, reason);
        }
    }

    fn clear_notifications(&mut self) {
        let ids: Vec<u32> = self.tray.notifications().iter().map(|message| message.id).collect();
        for id in ids {
            self.close_notification(id, CloseReason::Dismissed);
        }
        self.list_view.reset();
    }

    /// Tells the program that the user reacted, and puts the message away.
    fn react(&mut self, id: u32, key: &str) {
        let Some(notification) = self.tray.find(id) else {
            debug!(id, "The message is already gone");
            return;
        };
        let is_resident = notification.is_resident;
        if let Some(sharing) = &mut self.sharing {
            sharing.background.answer(id, Some(key));
        }
        if let Some(link) = &self.settings_link {
            self.wellbeing.answer(link.settings(), id, key);
        }
        if let Some(notices) = &self.notices {
            notices.action_invoked(id, key);
        }
        if !is_resident {
            self.close_notification(id, CloseReason::Dismissed);
        }
        self.menu = None;
    }

    /// Goes to what the message is about.
    fn open_notification(&mut self, compositor: &mut Compositor, id: u32) {
        if let Some(file) = self.saved_files.remove(&id) {
            compositor.launch(&command_to_open(&file));
            self.dismiss_notification(id);
            return;
        }
        let Some(notification) = self.tray.find(id) else {
            return;
        };
        let has_action = notification.has_default_action();
        let app = notification
            .app_id
            .as_deref()
            .and_then(|app_id| self.apps.of_window(app_id));
        match app {
            Some(app) if has_action => {
                if let Some(window) = self.last_window(compositor, app) {
                    self.show_window(compositor, window);
                }
            }
            Some(app) => self.open_from_dash(compositor, app),
            None => {}
        }
        if has_action {
            self.react(id, DEFAULT_ACTION);
        } else {
            self.dismiss_notification(id);
        }
    }

    fn dismiss_notification(&mut self, id: u32) {
        self.close_notification(id, CloseReason::Dismissed);
        self.menu = None;
    }

    fn press_notification_button(&mut self, compositor: &mut Compositor, id: u32, index: usize) {
        let action = self
            .tray
            .find(id)
            .and_then(|message| message.buttons().nth(index).cloned());
        let Some(action) = action else {
            return;
        };
        let file = self.saved_files.get(&id).filter(|_| action.key == SHOW_IN_FILES);
        if let Some(file) = file {
            compositor.launch(&command_to_show(file));
            self.dismiss_notification(id);
        } else {
            self.react(id, &action.key);
        }
    }

    fn toggle_menu(&mut self, menu: Menu) {
        self.list_view.reset();
        if let Some(devices) = &mut self.devices {
            devices.brightness.read();
        }
        self.menu = if self.menu == Some(menu) { None } else { Some(menu) };
        self.select_day(ZonedDateTime::now().date());
        if let Some(agenda) = self.agenda.as_mut().filter(|_| self.menu == Some(Menu::Calendar)) {
            agenda.read_month(self.month);
        }
        self.sub_menu = None;
    }

    /// Opens or closes the overview, or goes on to the applications after the second of two quick clicks.
    fn click_corner(&mut self, now: Instant) {
        let last = self.corner_clicked_at.replace(now);
        let is_second = last.is_some_and(|last| now.duration_since(last) <= DOUBLE_PRESS_TIME);
        if is_second {
            self.corner_clicked_at = None;
            self.menu = None;
            self.overview.show(stage::APPS);
        } else {
            self.toggle_overview(stage::WINDOWS);
        }
    }

    fn toggle_overview(&mut self, target: f32) {
        self.menu = None;
        let is_there = if target >= stage::APPS {
            self.overview.is_grid_open()
        } else {
            self.overview.is_open()
        };
        self.overview.show(if is_there { stage::DESKTOP } else { target });
    }

    fn launch(&mut self, compositor: &mut Compositor, app: usize) {
        compositor.launch(&self.apps.apps()[app].command());
        self.overview.hide();
    }

    /// Lets an application show something it found, or all of it.
    fn open_result(&mut self, compositor: &mut Compositor, answer: usize, result: Option<usize>) {
        let Some(search) = &self.search else {
            return;
        };
        let found = result.and_then(|number| search.answer(answer)?.results.get(number));
        if let Some(text) = found.and_then(|result| result.copied.clone()) {
            compositor.copy(COPIED_TEXT, Arc::new(text.into_bytes()));
        }
        compositor.expect_window();
        search.open(answer, result, compositor.new_start_token());
        self.overview.hide();
    }

    /// Asks applications what fits to the typed words.
    fn follow_search(&mut self) {
        let Some(search) = &mut self.search else {
            return;
        };
        let query = if self.overview.is_open() {
            self.overview.query.as_str()
        } else {
            ""
        };
        let settings = self.settings_link.as_ref().map(|link| link.settings());
        let apps = &self.apps;
        search.follow(query, || {
            let Some(settings) = settings.filter(|settings| settings.has_app_search) else {
                return Vec::new();
            };
            let installed = installed_providers(&data_folders());
            let chosen = chosen_providers(installed, settings).into_iter();
            let is_wanted = |(provider, is_on): (SearchProvider, bool)| {
                (is_on && apps.position(&provider.app).is_some()).then_some(provider)
            };
            chosen.filter_map(is_wanted).collect()
        });
    }

    /// Returns the window of an application that was used last.
    fn last_window(&self, compositor: &Compositor, app: usize) -> Option<WindowId> {
        compositor.recent_windows().into_iter().find(|id| {
            compositor
                .window(*id)
                .is_some_and(|window| self.apps.of_window(&window.app_id()) == Some(app))
        })
    }

    /// Goes to the last used window of an application, or starts it.
    fn open_from_dash(&mut self, compositor: &mut Compositor, app: usize) {
        match self.last_window(compositor, app) {
            Some(id) => self.show_window(compositor, id),
            None => self.launch(compositor, app),
        }
    }

    /// Goes through the windows of an application, or starts it when it has none.
    fn dash_app_clicked(&mut self, compositor: &mut Compositor, app: usize) {
        let is_of_app = |id: &WindowId| {
            let window = compositor.window(*id);
            window.is_some_and(|window| self.apps.of_window(&window.app_id()) == Some(app))
        };
        let is_in_use = !self.overview.is_open() && compositor.focused_window().is_some_and(|id| is_of_app(&id));
        let next = compositor.recent_windows().into_iter().rfind(is_of_app);
        match next.filter(|_| is_in_use) {
            Some(id) => self.show_window(compositor, id),
            None => self.open_from_dash(compositor, app),
        }
    }

    /// Starts a terminal, even when one is open.
    fn open_terminal(&mut self, compositor: &mut Compositor) {
        const TERMINALS: [&str; 3] = ["org.runome.Console", "org.gnome.Console", "org.gnome.Terminal"];
        let terminal = TERMINALS.iter().find_map(|id| self.apps.position(id));
        if let Some(app) = terminal {
            self.launch(compositor, app);
        }
    }

    /// Returns the application a key of the keyboard opens.
    fn app_for_key(&self, key: LaunchKey) -> Option<usize> {
        const FILES: &[&str] = &["org.runome.Nautilus", "org.gnome.Nautilus"];
        const CALCULATORS: &[&str] = &["org.gnome.Calculator", "org.kde.kcalc", "galculator"];
        let installed = |ids: &[&str]| ids.iter().find_map(|id| self.apps.position(id));
        let usual = |kind: &str| {
            let apps = FileApps::load();
            let app = apps.for_kind(kind).first().map(|app| app.id.clone())?;
            self.apps.position(&app)
        };
        match key {
            LaunchKey::Files => installed(FILES),
            LaunchKey::Calculator => installed(CALCULATORS),
            LaunchKey::Settings => installed(&[SETTINGS_APP]),
            LaunchKey::Browser => usual("x-scheme-handler/https"),
            LaunchKey::Mail => usual("x-scheme-handler/mailto"),
            LaunchKey::Player => usual("audio/mpeg"),
        }
    }

    /// Opens the application of a key, or goes to its window.
    fn launch_for_key(&mut self, compositor: &mut Compositor, key: LaunchKey) {
        match self.app_for_key(key) {
            Some(app) => self.dash_app_clicked(compositor, app),
            None => warn!(?key, "No installed application belongs to this key"),
        }
    }

    /// Lets fingers take hold of the workspaces, the overview or the pages, unless something else is in the way.
    fn take_hold(&mut self, compositor: &Compositor, axis: SwipeAxis) {
        let is_covered = self.lock_screen.is_some()
            || self.has_dialog()
            || self.screenshots.is_asking()
            || self.switcher.is_open()
            || self.overview.grid.is_renaming();
        if is_covered {
            return;
        }
        self.menu = None;
        self.context_menu = None;
        let count = compositor.workspaces().count();
        let swipe = self.overview.take_hold(axis, count, self.screen, &self.apps);
        self.swipe = Some(swipe);
    }

    /// Goes to the stop where the fingers left the view.
    fn finish_swipe(&mut self, compositor: &mut Compositor, speed: Option<f32>) {
        let Some(swipe) = self.swipe.take() else {
            return;
        };
        let stop = swipe.stop(speed);
        match swipe.moved {
            Moved::Overview => self.overview.show(stop),
            Moved::Pages => self.overview.grid.show_page(stop as usize),
            Moved::Workspaces => {
                compositor.activate_workspace(stop as usize);
                let number = compositor.workspaces().active();
                self.overview.settle_at_workspace(stop, number);
            }
        }
    }

    /// Keeps an application in the dash or takes it out.
    fn pin(&mut self, app: usize, is_pinned: bool) {
        let mut pinned = self.dash.pinned(&self.apps);
        pinned.retain(|other| *other != app);
        if is_pinned {
            pinned.push(app);
        }
        self.keep_pins(&pinned);
    }

    fn keep_pins(&mut self, pinned: &[usize]) {
        let ids: Vec<String> = pinned.iter().map(|app| self.apps.apps()[*app].id.clone()).collect();
        self.dash.set_pins(Some(ids.clone()));
        if let Some(link) = &mut self.settings_link {
            link.change(|settings| {
                settings.has_own_pins = true;
                settings.pinned_apps = ids;
            });
        }
    }

    /// Pins an application in the place of another one, which moves aside.
    fn pin_at(&mut self, app: usize, other: Option<usize>) {
        let mut pinned = self.dash.pinned(&self.apps);
        let place_of = |pinned: &[usize], app: usize| pinned.iter().position(|known| *known == app);
        let from = place_of(&pinned, app);
        let to = other.and_then(|other| place_of(&pinned, other));
        if other == Some(app) || (to.is_none() && from.is_some()) {
            return;
        }
        pinned.retain(|known| *known != app);
        // The other one moved up when the application was in front of it.
        pinned.insert(to.unwrap_or(pinned.len()), app);
        self.keep_pins(&pinned);
    }

    fn change_folders(&mut self, folders: Vec<AppFolder>) {
        self.overview.grid.set_folders(folders.clone());
        if let Some(link) = &mut self.settings_link {
            link.change(|settings| settings.app_folders = folders);
        }
    }

    fn finish_renaming(&mut self) {
        if let Some(folders) = self.overview.grid.finish_renaming() {
            self.change_folders(folders);
        }
    }

    fn leave_folder(&mut self, app: usize) {
        let mut folders = self.overview.grid.folders().to_vec();
        app_grid::take_out(&mut folders, &self.apps.apps()[app].id);
        self.change_folders(folders);
    }

    /// Follows an application that the user drags and returns whether there is one.
    fn drag_app(&mut self, position: Point) -> bool {
        if let Some(dragged) = &mut self.overview.grid.dragged {
            dragged.at = position;
            self.hovered = self.targets.at(position);
            if let Some(Target::GridPage(page)) = self.hovered {
                self.overview.grid.show_page(page);
            }
            return true;
        }
        let Some(from) = self.grabbed_at else {
            return false;
        };
        let (app, is_from_dash) = match self.pressed {
            Some(Target::DashApp(app)) => (app, true),
            Some(Target::App(app)) if !self.overview.is_searching() => (app, false),
            _ => return false,
        };
        let distance = (position.x - from.x).hypot(position.y - from.y);
        if distance < DRAG_DISTANCE {
            return false;
        }
        self.pressed = None;
        self.overview.grid.dragged = Some(DraggedApp {
            app,
            is_from_dash,
            at: position,
        });
        true
    }

    /// Puts a dragged application where the pointer is.
    fn drop_app(&mut self, dragged: DraggedApp, position: Point) {
        let DraggedApp { app, is_from_dash, .. } = dragged;
        let onto = match self.targets.at(position) {
            Some(Target::DashApp(other)) => return self.pin_at(app, Some(other)),
            Some(Target::ShowApps) => return self.pin_at(app, None),
            _ if is_from_dash => return,
            Some(Target::CloseFolder) => {
                self.leave_folder(app);
                return self.overview.grid.close_folder();
            }
            _ if self.overview.grid.is_folder_open() => return,
            Some(Target::App(other)) => GridItem::App(other),
            Some(Target::Folder(folder)) => GridItem::Folder(folder),
            _ => return,
        };
        let mut folders = self.overview.grid.folders().to_vec();
        app_grid::put(&mut folders, &self.apps, app, onto);
        self.change_folders(folders);
    }

    /// Opens the menu of a part of the dash and returns whether it has one.
    fn open_dash_menu(&mut self, compositor: &Compositor, target: Target) -> bool {
        let Some(tile) = self.targets_at(self.pointer).area(target) else {
            return false;
        };
        let anchor = Anchor::Beside(tile, self.dash.style().edge);
        let menu = match target {
            Target::DashApp(app) => {
                let is_pinned = self.dash.pinned(&self.apps).contains(&app);
                ContextMenu::for_app(compositor, &self.apps, app, is_pinned, anchor)
            }
            Target::ShowApps => ContextMenu::for_dock(anchor),
            Target::App(app) => {
                let is_pinned = self.dash.pinned(&self.apps).contains(&app);
                let anchor = Anchor::Pointer(self.pointer);
                let menu = ContextMenu::for_app(compositor, &self.apps, app, is_pinned, anchor);
                if self.overview.grid.is_folder_open() {
                    menu.with_way_out(app)
                } else {
                    menu
                }
            }
            Target::Folder(folder) => ContextMenu::for_folder(folder, self.pointer),
            _ => return false,
        };
        self.menu = None;
        self.context_menu = Some(menu);
        true
    }

    fn run_menu_command(&mut self, compositor: &mut Compositor, command: MenuCommand) {
        self.context_menu = None;
        match command {
            MenuCommand::ShowWindow(id) => self.show_window(compositor, id),
            MenuCommand::NewWindow(app) => self.launch(compositor, app),
            MenuCommand::AppAction { app, index } => {
                if let Some(action) = self.apps.apps()[app].actions.get(index) {
                    compositor.launch(&action.command());
                    self.overview.hide();
                }
            }
            MenuCommand::Pin(app) => self.pin(app, true),
            MenuCommand::Unpin(app) => self.pin(app, false),
            MenuCommand::Quit(app) => {
                let is_of_app = |id: &WindowId| {
                    let window = compositor.window(*id);
                    window.is_some_and(|window| self.apps.of_window(&window.app_id()) == Some(app))
                };
                let windows: Vec<WindowId> = compositor.recent_windows().into_iter().filter(is_of_app).collect();
                for id in windows {
                    compositor.close_window(id);
                }
            }
            MenuCommand::TakePicture(id) => self.screenshots.take_window(compositor, id),
            MenuCommand::Minimize(id) => compositor.minimize_window(id),
            MenuCommand::Place(id, placement) => compositor.place_window(id, placement),
            MenuCommand::Move(id) => compositor.move_with_pointer(id),
            MenuCommand::Resize(id) => compositor.resize_with_pointer(id),
            MenuCommand::SetAbove(id, is_above) => compositor.set_above(id, is_above),
            MenuCommand::SetOnAllWorkspaces(id, is_on_all) => compositor.set_on_all_workspaces(id, is_on_all),
            MenuCommand::MoveToWorkspace(id, workspace) => {
                compositor.move_to_workspace(id, workspace);
                compositor.activate_window(id);
            }
            MenuCommand::MoveToScreen(id, direction) => compositor.move_to_screen(id, direction),
            MenuCommand::Close(id) => compositor.close_window(id),
            MenuCommand::OpenSettings => self.open_settings(compositor),
            MenuCommand::OpenSettingsPage(page) => self.open_settings_page(compositor, page),
            MenuCommand::OpenTerminal => self.open_terminal(compositor),
            MenuCommand::OpenFolder(folder) => self.overview.grid.open_folder(folder),
            MenuCommand::RenameFolder(folder) => {
                self.overview.grid.open_folder(folder);
                self.overview.grid.start_renaming();
            }
            MenuCommand::DissolveFolder(folder) => {
                let mut folders = self.overview.grid.folders().to_vec();
                folders.remove(folder);
                self.change_folders(folders);
            }
            MenuCommand::LeaveFolder(app) => self.leave_folder(app),
        }
    }

    /// Draws the bar with the applications.
    fn paint_dash(&mut self, compositor: &Compositor, now: Instant, scene: &mut Scene) {
        let context = DashContext {
            compositor,
            apps: &self.apps,
            hovered: self.hovered.filter(|_| !self.is_elsewhere(self.pointer)),
            now,
            corner: Point::default(),
            room: self.keyboard.room(),
            top: PANEL_HEIGHT,
            openness: self.overview.openness(now),
            is_grid_open: self.overview.is_grid_open(),
        };
        self.dash.paint(&context, &mut self.painter, scene);
    }

    fn show_window(&mut self, compositor: &mut Compositor, id: WindowId) {
        compositor.activate_window(id);
        self.overview.hide();
    }

    fn clicked(&mut self, compositor: &mut Compositor, target: Target) {
        match target {
            Target::Activities => self.click_corner(Instant::now()),
            Target::Clock => self.toggle_menu(Menu::Calendar),
            Target::SystemMenu => self.toggle_menu(Menu::System),
            Target::PreviousMonth => self.show_month_beside(false),
            Target::NextMonth => self.show_month_beside(true),
            Target::Today => self.select_day(ZonedDateTime::now().date()),
            Target::CalendarDay(offset) => self.select_day(first_shown_day(self.month).saturating_add(offset.days())),
            Target::AddEvent => {
                let day = self.agenda.as_ref().map_or(self.month, |agenda| agenda.selected);
                self.menu = None;
                self.entry_dialog = Some(EntryDialog::Event(EventDialog::new(day)));
            }
            Target::RemoveEvent(place) => {
                if let Some(agenda) = &mut self.agenda
                    && let Some(id) = agenda.event_id(place)
                {
                    agenda.remove(id);
                }
            }
            Target::WorldClocks | Target::Weather => self.open_settings_page(compositor, SettingsPage::DateTime),
            Target::DarkStyle => self.toggle_scheme(),
            Target::RotationLock => self.toggle_rotation_lock(),
            Target::Tiling => self.toggle_tiling(false),
            Target::NightLight => {
                if let Some(link) = &mut self.settings_link {
                    link.change(|settings| settings.has_night_light = !settings.has_night_light);
                }
            }
            Target::MuteSpeaker | Target::Wireless | Target::Bluetooth | Target::PowerMode => {
                self.toggle_device(target)
            }
            Target::Wired | Target::Tunnels | Target::Airplane | Target::KeyboardLight => self.toggle_device(target),
            Target::ScreenshotButton => {
                self.menu = None;
                self.screenshots.ask(compositor, self.pointer, false);
            }
            Target::BatteryButton => self.open_settings_page(compositor, SettingsPage::Power),
            Target::SubMenu(list) => self.open_list(compositor, Some(list)),
            Target::CloseSubMenu => self.open_list(compositor, None),
            Target::ListRow(row) => self.choose_in_list(compositor, row),
            Target::LockButton => self.lock(compositor),
            Target::SettingsButton => self.open_settings(compositor),
            Target::Notification(id) => self.open_notification(compositor, id),
            Target::CloseNotification(id) => self.close_notification(id, CloseReason::Dismissed),
            Target::ExpandNotification(id) => self.cards.toggle(id),
            Target::NotificationAction { id, index } => self.press_notification_button(compositor, id, index),
            Target::ClearNotifications => self.clear_notifications(),
            Target::DoNotDisturb => self.toggle_do_not_disturb(),
            Target::DialogCancel => self.close_question(),
            Target::DialogConfirm => self.confirm_question(compositor),
            Target::ShareMemory => {
                if let Some(sharing) = &mut self.sharing {
                    sharing.toggle_memory();
                }
            }
            Target::ShareChoice(number) => {
                if let Some(sharing) = &mut self.sharing {
                    sharing.choose(number);
                }
            }
            Target::StopSharing => {
                if let Some(sharing) = &mut self.sharing {
                    sharing.stop_all(compositor);
                }
            }
            Target::StopRecording => self.recorder.stop(),
            Target::ScreenKeyboard => {
                let strokes = self.keyboard.toggle();
                screen_keyboard::send(compositor, strokes);
            }
            Target::KeyboardLayout => self.next_layout(),
            Target::Search => self.keyboard.invite(),
            Target::Window(id) => self.show_window(compositor, id),
            Target::CloseWindow(id) => compositor.close_window(id),
            Target::Workspace(index) => {
                if compositor.workspaces().active() == index {
                    self.overview.hide();
                } else {
                    compositor.activate_workspace(index);
                }
            }
            Target::DashApp(app) => self.dash_app_clicked(compositor, app),
            Target::ShowApps if self.overview.is_grid_open() => self.overview.show(stage::WINDOWS),
            Target::ShowApps => self.overview.show(stage::APPS),
            Target::App(app) => self.launch(compositor, app),
            Target::SearchResult { answer, result } => self.open_result(compositor, answer, Some(result)),
            Target::SearchApp(answer) => self.open_result(compositor, answer, None),
            Target::ClearSearch => self.overview.clear_search(),
            Target::GridPage(page) => self.overview.grid.show_page(page),
            Target::Folder(folder) => self.overview.grid.open_folder(folder),
            Target::FolderName => {
                self.overview.grid.start_renaming();
                self.keyboard.invite();
            }
            Target::FolderPage(page) => self.overview.grid.show_folder_page(page),
            Target::CloseFolder => {
                self.finish_renaming();
                self.overview.grid.close_folder();
            }
            Target::MenuEntry(row) => {
                let command = self.context_menu.as_ref().and_then(|menu| menu.command(row));
                if let Some(command) = command {
                    self.run_menu_command(compositor, command);
                }
            }
            // These are only on the login screen.
            Target::GreeterAccount(_)
            | Target::GreeterBack
            | Target::GreeterDesktops
            | Target::GreeterDesktop(_)
            | Target::GreeterAssistance
            | Target::LargeText
            | Target::RevealAnswer
            | Target::SubmitAnswer
            | Target::SwitchUser => {}
            Target::Surface | Target::Slider(_) => {}
        }
    }

    fn lock(&mut self, compositor: &mut Compositor) {
        if self.unlocker.is_none() || self.lock_screen.is_some() {
            return;
        }
        self.menu = None;
        self.context_menu = None;
        self.entry_dialog = None;
        self.stuck_dialog = None;
        self.dialog = None;
        if let Some(permissions) = &mut self.permissions {
            permissions.forget_typed();
        }
        self.switcher.finish();
        let user = LockedUser::current();
        let portraits = Portraits::of_account(&user.account, compositor.waker());
        self.lock_screen = Some(LockScreen::new(user, portraits));
        compositor.lock();
    }

    fn unlock(&mut self, compositor: &mut Compositor) {
        if self.lock_screen.take().is_some() {
            compositor.unlock();
            if let Some(login) = &self.login {
                login.lock_changed(false);
            }
        }
    }

    /// Locks or unlocks when the login manager, the password check or the time says so.
    fn follow_lock(&mut self, compositor: &mut Compositor) {
        while let Some(event) = self.login.as_ref().and_then(LoginWatch::event) {
            match event {
                LoginEvent::Lock if self.lock_screen.is_some() => self.report_locked(),
                LoginEvent::Lock => self.lock(compositor),
                LoginEvent::Unlock => self.unlock(compositor),
            }
        }
        let answer = self.unlocker.as_ref().and_then(Unlocker::answer);
        let is_open = match (&mut self.lock_screen, answer) {
            (Some(screen), Some(answer)) => screen.answered(answer),
            _ => false,
        };
        if is_open {
            self.unlock(compositor);
        }
        if self.until_lock(compositor) == Some(Duration::ZERO) {
            self.lock(compositor);
        }
    }

    /// Lets somebody else log in while this desktop waits behind its lock.
    fn switch_user(&mut self, compositor: &mut Compositor) {
        self.lock(compositor);
        if let Some(session) = &self.session {
            session.switch_user();
        }
    }

    /// Checks a password that is complete.
    fn check_password(&self, compositor: &Compositor, password: Option<Zeroizing<String>>) {
        if let Some((password, unlocker)) = password.zip(self.unlocker.as_ref()) {
            unlocker.check(password, compositor.waker());
        }
    }

    fn report_locked(&self) {
        if let Some(login) = &self.login {
            login.lock_changed(true);
        }
    }

    /// Shows the keyboard on the screen when it is the way to type.
    fn follow_keyboard(&mut self, compositor: &mut Compositor) {
        let is_always_wanted = self
            .settings_link
            .as_ref()
            .is_some_and(|link| link.settings().has_screen_keyboard);
        let is_offered = is_always_wanted || compositor.is_touched();
        compositor.follow_text_fields(is_offered);
        let is_typing = if let Some(lock_screen) = &self.lock_screen {
            lock_screen.is_asking()
        } else if self.has_keyboard() {
            let is_searching = self.overview.is_searching() || self.keyboard.is_invited();
            self.is_asking_permission() || self.overview.is_open() && is_searching
        } else {
            compositor.is_in_text_field()
        };
        let need = Need { is_offered, is_typing };
        let strokes = self.keyboard.follow(self.screen, need);
        screen_keyboard::send(compositor, strokes);
    }

    /// Offers a press to the keyboard on the screen, which lies over everything.
    fn press_keyboard(&mut self, compositor: &mut Compositor, presser: Presser, position: Point) -> bool {
        let strokes = self.keyboard.press(presser, position);
        let is_used = strokes.is_some();
        screen_keyboard::send(compositor, strokes.unwrap_or_default());
        is_used
    }

    fn paint_lock_screen(&mut self, compositor: &Compositor, screen: Size, clock: &ZonedDateTime) -> Vec<Actor> {
        let mut scene = Scene::default();
        let layout = &compositor.preferences().keyboard_layout;
        self.keyboard.paint(layout, &mut self.painter, &mut scene);
        self.level_popup
            .paint(screen, self.painted_at, &mut self.painter, &mut scene);
        if let Some(lock_screen) = &mut self.lock_screen {
            let wallpaper = self.background.wallpaper(screen, false, &self.painter);
            let shade = self.background.shade();
            let around = Surroundings {
                screen,
                room: self.keyboard.room(),
                now: clock,
                is_24h: self.clock_style.is_24h,
                is_caps_lock_on: compositor.is_caps_lock_on(),
                wallpaper: &wallpaper,
                shade: &shade,
                hovered: self.hovered,
            };
            lock_screen.paint(&around, &mut self.painter, &mut scene);
        }
        self.targets = scene.targets;
        scene.actors
    }

    /// Returns when the screen has to be painted again even if nothing happens.
    fn next_paint(&self, compositor: &Compositor, clock: &ZonedDateTime) -> Duration {
        let until_banner_ends = self.tray.until_change(self.painted_at);
        let until_popup_ends = self.level_popup.until_change(self.painted_at);
        let until_idle = [self.until_lock(compositor), self.until_suspend(compositor)];
        let settings = self.settings_link.as_ref().map(SettingsLink::settings);
        let until_break = settings.and_then(|settings| self.wellbeing.until_change(settings, compositor.idle_time()));
        let until_clock_changes = if self.clock_style.has_seconds {
            UNTIL_NEXT_SECOND
        } else {
            until_next_minute(clock)
        };
        until_idle
            .into_iter()
            .chain([until_banner_ends, until_popup_ends, self.recorder.until_change()])
            .chain([self.screenshots.until_change(self.painted_at)])
            .chain([self.until_choice(self.painted_at), until_break])
            .flatten()
            .fold(until_clock_changes, Duration::min)
    }

    fn ask_to_leave(&mut self, ending: Ending) {
        self.menu = None;
        self.overview.hide();
        self.dialog = Some(EndDialog::new(ending));
    }

    fn is_asking_permission(&self) -> bool {
        self.permissions.as_ref().is_some_and(Permissions::is_open)
    }

    fn is_asking_to_share(&self) -> bool {
        self.sharing.as_ref().is_some_and(Sharing::is_asking)
    }

    /// Whether the desktop itself asks something.
    fn has_own_dialog(&self) -> bool {
        self.dialog.is_some() || self.entry_dialog.is_some() || self.stuck_dialog.is_some()
    }

    /// Whether a dialog waits for an answer, which comes before everything else.
    fn has_dialog(&self) -> bool {
        self.has_own_dialog() || self.is_asking_permission() || self.is_asking_to_share()
    }

    fn close_question(&mut self) {
        if let Some(permissions) = self.permissions.as_mut().filter(|permissions| permissions.is_open()) {
            permissions.cancel();
        } else if let Some(sharing) = self.sharing.as_mut().filter(|sharing| sharing.is_asking()) {
            sharing.cancel();
        } else if self.entry_dialog.take().is_none() && self.stuck_dialog.take().is_none() {
            self.dialog = None;
        }
    }

    fn confirm_question(&mut self, compositor: &mut Compositor) {
        if let Some(permissions) = self.permissions.as_mut().filter(|permissions| permissions.is_open()) {
            permissions.confirm();
        } else if let Some(sharing) = self.sharing.as_mut().filter(|sharing| sharing.is_asking()) {
            sharing.confirm(compositor);
        } else if let Some(dialog) = &mut self.entry_dialog {
            let text = dialog.text().trim().to_owned();
            let Some(answer) = dialog.answer() else {
                return;
            };
            self.entry_dialog = None;
            match answer {
                Answer::Command(command) => {
                    self.earlier_commands.add(&text);
                    compositor.launch(&command);
                }
                Answer::Event(event) => {
                    if let Some(agenda) = &mut self.agenda {
                        agenda.add(event);
                    }
                }
            }
        } else if let Some(dialog) = self.stuck_dialog.take() {
            compositor.end_program(dialog.window);
        } else {
            self.leave(compositor);
        }
    }

    /// Shows the next question for a password once nothing else is open.
    fn follow_permissions(&mut self) {
        let is_busy = self.has_own_dialog()
            || self.is_asking_to_share()
            || self.screenshots.is_asking()
            || self.switcher.is_open()
            || self.lock_screen.is_some();
        let Some(permissions) = &mut self.permissions else {
            return;
        };
        if permissions.follow(!is_busy) {
            self.menu = None;
            self.overview.hide();
        }
    }

    /// Follows the programs that see the screen, and shows the next question of one once nothing else is open.
    fn follow_sharing(&mut self, compositor: &mut Compositor) {
        let is_busy = self.has_own_dialog()
            || self.is_asking_permission()
            || self.screenshots.is_asking()
            || self.switcher.is_open()
            || self.lock_screen.is_some();
        let Some(sharing) = &mut self.sharing else {
            return;
        };
        let has_question = sharing.follow(compositor, &self.apps, !is_busy);
        let picture_request = sharing.next_picture_request(!is_busy && !has_question);
        if has_question || picture_request.is_some() {
            self.menu = None;
        }
        if has_question {
            self.overview.hide();
        }
        self.screenshots.follow_programs();
        if let Some(request) = picture_request {
            self.screenshots.answer(compositor, request, self.pointer);
        }
    }

    /// Ends the session the way the open dialog says.
    fn leave(&mut self, compositor: &mut Compositor) {
        let Some((ending, is_forced)) = self.dialog.as_mut().and_then(EndDialog::confirm) else {
            return;
        };
        match &self.session {
            Some(session) => session.end(ending, is_forced),
            None => compositor.quit(),
        }
    }

    /// Lists running applications by when they were last used.
    fn switcher_items(&self, compositor: &Compositor) -> Vec<SwitcherItem> {
        let mut seen = Vec::new();
        let mut items = Vec::new();
        for id in compositor.recent_windows() {
            let Some(window) = compositor.window(id) else {
                continue;
            };
            let app_id = window.app_id();
            if seen.contains(&app_id) {
                continue;
            }
            let app = self.apps.of_window(&app_id).map(|index| &self.apps.apps()[index]);
            items.push(SwitcherItem {
                choice: Choice::Window(id),
                name: app.map_or_else(|| window.title(), |app| app.name.clone()),
                picture: ItemPicture::Icon(app.map_or_else(|| app_id.clone(), |app| app.icon.clone())),
            });
            seen.push(app_id);
        }
        items
    }

    /// Changes the name of a folder.
    fn name_key(&mut self, press: KeyPress) {
        match press.key {
            Keysym::Escape => self.overview.grid.cancel_renaming(),
            Keysym::Return | Keysym::KP_Enter => self.finish_renaming(),
            Keysym::BackSpace => self.overview.grid.erase_from_name(),
            _ => {
                if let Some(character) = press.character {
                    self.overview
                        .grid
                        .type_name(character.encode_utf8(&mut [0; char::MAX_LEN_UTF8]));
                }
            }
        }
    }

    fn overview_key(&mut self, compositor: &mut Compositor, press: KeyPress) {
        if self.overview.grid.is_renaming() {
            self.name_key(press);
            return;
        }
        if !self.overview.is_searching() && self.focus_key(compositor, press) {
            return;
        }
        if self.overview.grid.is_folder_open() && press.key == Keysym::Escape {
            self.overview.grid.close_folder();
            return;
        }
        match press.key {
            Keysym::Escape if self.overview.is_searching() => self.overview.clear_search(),
            Keysym::Escape if self.overview.is_grid_open() => self.overview.show(stage::WINDOWS),
            Keysym::Escape => self.overview.hide(),
            Keysym::BackSpace => self.overview.erase_character(),
            Keysym::Return | Keysym::KP_Enter => {
                if let Some(target) = self.overview.marked_result(&self.apps, self.search.as_ref()) {
                    self.clicked(compositor, target);
                }
            }
            key if self.overview.is_searching() && way_of(key).is_some() => self.step_result(way_of(key)),
            Keysym::Left | Keysym::Right => self.step_view(compositor, press.key == Keysym::Right),
            Keysym::Page_Up | Keysym::Page_Down => self.step_view(compositor, press.key == Keysym::Page_Down),
            _ => {
                if let Some(character) = press.character {
                    self.overview.type_character(character);
                }
            }
        }
    }

    /// Goes to the next result in a direction.
    fn step_result(&mut self, way: Option<Way>) {
        let current = self.overview.marked_result(&self.apps, self.search.as_ref());
        let next = way.and_then(|way| focus::next(&self.targets, current, way, Target::is_found));
        if next.is_some() {
            self.overview.key_result = next;
            // The pointer may still be over another result.
            self.hovered = None;
        }
    }

    /// Goes to the next page of applications or the next workspace, whichever is in view.
    fn step_view(&mut self, compositor: &mut Compositor, is_forward: bool) {
        if self.overview.is_grid_open() {
            self.overview.step_page(is_forward, self.screen, &self.apps);
            return;
        }
        let active = compositor.workspaces().active();
        let index = if is_forward {
            active + 1
        } else {
            active.saturating_sub(1)
        };
        compositor.activate_workspace(index);
    }
}

impl Shell for RunomeShell {
    fn started(&mut self, compositor: &mut Compositor) {
        self.dash.usual_pins = favorites::find(&self.apps);
        self.start_reader(compositor);
        match KeyMonitor::start() {
            Ok(monitor) => self.key_monitor = Some(monitor),
            Err(error) => error!(%error, "Could not let screen readers hear keys"),
        }
        if self.unlocker.is_none() {
            warn!("The screen cannot lock because runome-unlock is not installed");
        }
        if self.role.owns_screen {
            match LoginWatch::start(compositor.waker()) {
                Ok(login) => self.login = Some(login),
                Err(error) => error!(%error, "Could not follow the login manager"),
            }
            let waker = compositor.waker();
            match Permissions::start(Arc::new(move || waker.wake())) {
                Ok(permissions) => self.permissions = Some(permissions),
                Err(error) => error!(%error, "Could not ask for passwords"),
            }
        }
        if self.role.is_in_session {
            match SessionLink::start(compositor.waker()) {
                Ok(session) => {
                    session.report_ready(compositor.program_variables());
                    self.session = Some(session);
                }
                Err(error) => error!(%error, "Could not talk to the session"),
            }
        }
        match Search::start(compositor.waker()) {
            Ok(search) => self.search = Some(search),
            Err(error) => error!(%error, "The search only finds applications"),
        }
        let waker = compositor.waker();
        match SettingsLink::start(move || waker.wake()) {
            Ok(link) => self.settings_link = Some(link),
            Err(error) => error!(%error, "Could not follow the settings"),
        }
        match Agenda::start(&compositor.waker()) {
            Ok(agenda) => self.agenda = Some(agenda),
            Err(error) => error!(%error, "There is no calendar"),
        }
        match Devices::start(&compositor.waker()) {
            Ok(devices) => self.devices = Some(devices),
            Err(error) => error!(%error, "Could not follow the devices"),
        }
        match NotificationServer::start(compositor.waker()) {
            Ok(notices) => self.notices = Some(notices),
            Err(error) => error!(%error, "Could not show notifications"),
        }
        let waker = compositor.waker();
        match Sharing::start(Arc::new(move || waker.wake())) {
            Ok(sharing) => self.sharing = Some(sharing),
            Err(error) => error!(%error, "Could not let programs ask to see the screen"),
        }
        compositor.launch(&self.program);
    }

    fn insets(&self) -> Insets {
        let mut insets = self.dash_insets();
        insets.top += PANEL_HEIGHT as i32;
        insets.bottom += self.keyboard.height() as i32;
        insets
    }

    fn other_insets(&self) -> Insets {
        if self.has_dash_elsewhere() {
            self.dash_insets()
        } else {
            Insets::default()
        }
    }

    fn paint(&mut self, compositor: &mut Compositor, screen: Size, scale: f32) -> Vec<Actor> {
        let now = Instant::now();
        let clock = ZonedDateTime::now();
        self.painted_at = now;
        self.screen = screen;
        self.painter.look.scale = scale;
        self.follow_settings(compositor);
        self.follow_night(compositor, &clock);
        self.follow_apps();
        let screens: Vec<Rect> = compositor.screens_for_shell().into_iter().map(to_rect).collect();
        self.other_screens.retain(|known| screens.contains(&known.area));
        self.refresh_status(now);
        self.follow_search();
        self.follow_orientation(compositor);
        if self.awake_wishes().keeps_screen_on {
            compositor.note_use();
        }
        self.title_bars.keep(|id| compositor.window(id).is_some());
        let was_locked = self.lock_screen.is_some();
        self.follow_lock(compositor);
        self.follow_idle_time(compositor);
        self.follow_wellbeing(compositor, &clock, now);
        self.follow_pictures(compositor, now);
        self.follow_recording(compositor, now);
        self.follow_permissions();
        self.follow_sharing(compositor);
        self.follow_background(compositor, now);
        self.follow_notifications(compositor, now);
        self.follow_keyboard(compositor);
        self.follow_choice(compositor, now);
        self.follow_reader(compositor);
        self.follow_agenda();
        // The program may have ended on its own.
        self.stuck_dialog
            .take_if(|dialog| compositor.window(dialog.window).is_none());
        compositor.redraw_after(self.next_paint(compositor, &clock));
        if self.lock_screen.is_some() {
            if !was_locked {
                self.report_locked();
            }
            self.menu_fading.forget();
            self.context_menu_fading.forget();
            self.question_fading.forget();
            let actors = self.paint_lock_screen(compositor, screen, &clock);
            self.tell_reader(compositor);
            return actors;
        }
        let refusal = self.session.as_ref().and_then(SessionLink::refusal);
        if let Some((dialog, refusal)) = self.dialog.as_mut().zip(refusal) {
            dialog.refused(refusal);
        }
        let mut scene = Scene::default();
        let layout = &compositor.preferences().keyboard_layout;
        self.keyboard.paint(layout, &mut self.painter, &mut scene);
        let room = self.keyboard.room();
        let shade = self.background.shade();
        let whole = Rect::from_size(screen);
        let backdrop = self.background.backdrop();
        self.screenshots
            .paint((whole, now), &shade, &backdrop, &mut self.painter, &mut scene);
        self.level_popup.paint(screen, now, &mut self.painter, &mut scene);
        self.paint_question(compositor, room, &mut scene);
        self.overview
            .grid
            .paint_dragged(&self.apps, &mut self.painter, &mut scene);
        self.switcher.paint(screen, &mut self.painter, &mut scene);
        self.paint_context_menu(whole, &mut scene);
        if self.overview.is_open() || !compositor.has_fullscreen_window() {
            self.paint_panel(compositor, &clock, &mut scene);
        } else {
            self.menu_fading.forget();
        }
        if let Some(banner) = self.tray.banner(now) {
            let place = (screen, self.hovered);
            self.cards
                .paint_banner(banner, &self.apps, place, &mut self.painter, &mut scene);
        }
        self.paint_snap_preview(compositor, &mut scene);
        if self.overview.is_open() || !compositor.has_fullscreen_window() {
            self.paint_dash(compositor, now, &mut scene);
        }
        let mut context = OverviewContext {
            compositor,
            apps: &self.apps,
            search: self.search.as_ref(),
            background: &mut self.background,
            hovered: self.hovered,
            now,
        };
        self.overview.paint(screen, &mut context, &mut self.painter, &mut scene);
        self.targets = scene.targets;
        self.tell_reader(compositor);
        scene.actors
    }

    fn paint_other_screen(
        &mut self,
        compositor: &mut Compositor,
        area: Rectangle<i32, Logical>,
        scale: f32,
    ) -> Vec<Actor> {
        self.painter.look.scale = scale;
        let now = self.painted_at;
        let mut scene = Scene::default();
        let screen = to_rect(area);
        let shade = self.background.shade();
        let mut other = self.take_other_screen(screen);
        if self.lock_screen.is_some() {
            other.targets = Targets::default();
            self.other_screens.push(other);
            scene.picture(&shade, screen, 1.0);
            return scene.actors;
        }
        let backdrop = self.background.backdrop();
        self.screenshots
            .paint((screen, now), &shade, &backdrop, &mut self.painter, &mut scene);
        let shade_opacity = SHADE_OPACITY * self.question_fading.openness(now);
        if shade_opacity > 0.0 {
            scene.picture(&shade, screen, shade_opacity);
        }
        if self.has_dialog() {
            // Nothing can be clicked before the question on the main screen has its answer.
            scene.target(screen, Target::Surface);
        }
        self.paint_context_menu(screen, &mut scene);
        self.paint_snap_preview(compositor, &mut scene);
        let is_in_overview = self.overview.openness(now) > stage::DESKTOP;
        let has_dash = self.has_dash_elsewhere();
        if has_dash && (is_in_overview || !compositor.is_covered(area)) {
            let is_here = screen.contains(self.pointer);
            let context = DashContext {
                compositor,
                apps: &self.apps,
                hovered: self.hovered.filter(|_| is_here),
                now,
                corner: screen.origin(),
                room: screen.size(),
                top: 0.0,
                openness: self.overview.openness(now),
                is_grid_open: self.overview.is_grid_open(),
            };
            other.dash.paint(&context, &mut self.painter, &mut scene);
        }
        if is_in_overview {
            let free = if has_dash {
                self.dash.style().free_area(screen.size())
            } else {
                Rect::from_size(screen.size())
            };
            let mut context = OverviewContext {
                compositor,
                apps: &self.apps,
                search: self.search.as_ref(),
                background: &mut self.background,
                hovered: self.hovered,
                now,
            };
            self.overview
                .paint_elsewhere(area, free, &mut context, &mut self.painter, &mut scene);
        } else {
            for window in compositor.windows_in(area).rev() {
                scene.window(window.id(), to_rect(compositor.place_of(window)));
            }
            let wallpaper = self.background.wallpaper_elsewhere(screen, false, &self.painter);
            scene.picture(&wallpaper, screen, 1.0);
        }
        other.targets = scene.targets;
        self.other_screens.push(other);
        scene.actors
    }

    fn title_bar(&mut self, title_bar: TitleBar, scale: f32) -> Texture {
        self.painter.look.scale = scale;
        self.title_bars.picture(title_bar, &mut self.painter)
    }

    fn is_animating(&self) -> bool {
        // The time now would miss the last step of an animation that ended after the frame was painted.
        self.overview.is_animating(self.painted_at)
            || self.dash.is_animating(self.painted_at)
            || self
                .other_screens
                .iter()
                .any(|screen| screen.dash.is_animating(self.painted_at))
            || self.tray.is_animating(self.painted_at)
            || self.level_popup.is_animating(self.painted_at)
            || self.screenshots.is_animating(self.painted_at)
            || self.menu_fading.is_animating(self.painted_at)
            || self.context_menu_fading.is_animating(self.painted_at)
            || self.question_fading.is_animating(self.painted_at)
    }

    fn has_keyboard(&self) -> bool {
        let has_question = self.has_dialog() || self.screenshots.is_asking();
        let has_menu = self.menu.is_some() || self.context_menu.is_some();
        let has_part = self.shortcuts.part.is_some();
        has_question || has_menu || has_part || self.overview.is_open() || self.switcher.is_open()
    }

    fn has_switcher(&self) -> bool {
        self.switcher.is_open()
    }

    fn pointer_moved(&mut self, compositor: &mut Compositor, position: Point) -> bool {
        let has_moved = self.pointer != position;
        self.pointer = position;
        if self.shortcuts.key_target.is_some() {
            if !has_moved {
                return self.has_keyboard();
            }
            self.give_keyboard_back();
        }
        self.dash.pointer_left();
        self.other_screens
            .iter_mut()
            .for_each(|screen| screen.dash.pointer_left());
        if self.keyboard.covers(position) && self.pressed.is_none() {
            self.hovered = None;
            return true;
        }
        if self.lock_screen.is_some() {
            self.hovered = self.targets.at(position);
            return true;
        }
        if self.screenshots.is_asking() {
            self.screenshots.pointer_moved(position);
            return true;
        }
        if self.drag_app(position) {
            return true;
        }
        if self.is_elsewhere(position) {
            self.hovered = self.target_at(position);
            let is_calling_dash = self.call_dash_elsewhere(compositor, position);
            let has_desktop = self.has_dialog() || self.overview.is_open() || self.context_menu.is_some();
            return self.hovered.is_some() || is_calling_dash || has_desktop;
        }
        if let Some(Target::Slider(slider)) = self.pressed {
            self.drag_slider(slider, position);
            return true;
        }
        self.follow_corner(compositor, position);
        self.hovered = self.targets.at(position);
        let is_calling_dash = !compositor.has_fullscreen_window() && self.dash.pointer_moved(position, self.screen);
        self.hovered.is_some() || is_calling_dash || self.has_keyboard()
    }

    fn pointer_shape(&self) -> CursorIcon {
        self.screenshots.pointer_shape()
    }

    fn button(&mut self, compositor: &mut Compositor, position: Point, button: MouseButton, is_pressed: bool) -> bool {
        if is_pressed {
            if self.press_keyboard(compositor, Presser::Pointer, position) {
                return true;
            }
        } else {
            let strokes = self.keyboard.release(Presser::Pointer);
            screen_keyboard::send(compositor, strokes);
        }
        if let Some(lock_screen) = &mut self.lock_screen {
            self.pressed = None;
            if is_pressed {
                let target = self.targets.at(position);
                let password = lock_screen.clicked(target);
                self.keyboard.invite();
                self.check_password(compositor, password);
                if target == Some(Target::SwitchUser) {
                    self.switch_user(compositor);
                }
            }
            return true;
        }
        if self.screenshots.is_asking() {
            self.screenshots.button(compositor, position, button, is_pressed);
            return true;
        }
        if !is_pressed && button == MouseButton::Left {
            self.grabbed_at = None;
            if let Some(dragged) = self.overview.grid.dragged.take() {
                self.drop_app(dragged, position);
                return true;
            }
        }
        let target = self.target_at(position);
        let has_desktop = self.has_dialog() || self.overview.is_open() || self.context_menu.is_some();
        if self.is_elsewhere(position) && target.is_none() && !has_desktop {
            // Going on with a window on another screen ends what the main one asks for.
            self.pressed = None;
            self.menu = None;
            return false;
        }
        if is_pressed {
            self.give_keyboard_back();
        }
        let is_ours = target.is_some() || self.has_keyboard();
        if is_pressed {
            self.pressed = target;
            let may_drag = button == MouseButton::Left && !self.is_elsewhere(position);
            self.grabbed_at = may_drag.then_some(position);
            if self.context_menu.is_some() && !matches!(target, Some(Target::MenuEntry(_) | Target::Surface)) {
                self.context_menu = None;
                self.pressed = None;
                return true;
            }
            if button == MouseButton::Right
                && let Some(target) = target
                && self.open_dash_menu(compositor, target)
            {
                self.pressed = None;
                return true;
            }
            // A click outside of a menu only closes it.
            let is_in_menu = target.is_some_and(Target::is_in_menu);
            if self.menu.is_some() && !is_in_menu {
                self.menu = None;
                self.pressed = None;
            }
            if let Some(Target::Slider(slider)) = self.pressed {
                self.drag_slider(slider, position);
            }
            return is_ours;
        }
        if let Some(target) = self.pressed.take()
            && Some(target) == self.target_at(position)
        {
            match (button, target) {
                (MouseButton::Left, target) => self.clicked(compositor, target),
                (MouseButton::Middle, Target::DashApp(app)) => self.launch(compositor, app),
                (MouseButton::Middle, Target::Window(id)) => compositor.close_window(id),
                _ => {}
            }
        }
        is_ours
    }

    fn finger_down(&mut self, compositor: &mut Compositor, finger: Finger, position: Point) -> bool {
        if self.press_keyboard(compositor, Presser::Finger(finger), position) {
            return true;
        }
        if self.target_at(position).is_none() && !self.has_keyboard() {
            self.keyboard.text_touched();
        }
        false
    }

    fn show_menu(&mut self, compositor: &mut Compositor, place: MenuPlace, position: Point) {
        if self.has_keyboard() || self.lock_screen.is_some() {
            return;
        }
        self.context_menu = match place {
            MenuPlace::Desktop => Some(ContextMenu::for_desktop(position)),
            MenuPlace::Window(id) => ContextMenu::for_window(compositor, id, position),
            MenuPlace::FocusedWindow(id) => {
                ContextMenu::for_window(compositor, id, position).map(ContextMenu::at_first)
            }
        };
    }

    fn finger_up(&mut self, compositor: &mut Compositor, finger: Finger) {
        let strokes = self.keyboard.release(Presser::Finger(finger));
        screen_keyboard::send(compositor, strokes);
    }

    fn swipes_with_one_finger(&self, position: Point) -> bool {
        let is_free = self.menu.is_none() && self.context_menu.is_none() && !self.has_dialog();
        let is_overview = self.overview.is_open() && !self.overview.is_searching();
        is_free && is_overview && !self.overview.grid.is_folder_open() && !self.keyboard.covers(position)
    }

    fn swipes_with_two_fingers(&self) -> bool {
        let settings = self.settings_link.as_ref().map(|link| link.settings());
        let is_allowed = settings.is_none_or(|settings| settings.has_two_finger_pages);
        let is_covered = self.lock_screen.is_some() || self.has_dialog();
        is_allowed && !is_covered && self.overview.is_open() && !self.overview.is_searching()
    }

    fn swiped(&mut self, compositor: &mut Compositor, swipe: Swipe) {
        match swipe {
            Swipe::Moved { axis, steps } => {
                if self.swipe.is_none_or(|swipe| swipe.axis != axis) {
                    self.take_hold(compositor, axis);
                }
                if let Some(swipe) = &mut self.swipe {
                    self.overview.follow_fingers(swipe, steps);
                }
            }
            Swipe::Ended { speed, .. } => self.finish_swipe(compositor, Some(speed)),
            Swipe::Cancelled { .. } => self.finish_swipe(compositor, None),
        }
    }

    fn press_taken_back(&mut self) {
        self.pressed = None;
        self.grabbed_at = None;
        self.hovered = None;
        self.overview.grid.dragged = None;
    }

    fn scrolled(&mut self, compositor: &mut Compositor, position: Point, notches: f64) -> bool {
        let target = self.target_at(position);
        if matches!(target, Some(Target::SystemMenu | Target::Slider(SliderKind::Volume))) {
            self.change_volume(-notches as f32 * LEVEL_STEP);
            return true;
        }
        if !self.has_keyboard() {
            return false;
        }
        self.scroll_rest += notches;
        if self.scroll_rest.abs() >= 1.0 && self.is_asking_to_share() {
            if let Some(sharing) = &mut self.sharing {
                sharing.scroll(self.scroll_rest > 0.0);
            }
            self.scroll_rest = 0.0;
        } else if self.scroll_rest.abs() >= 1.0 && self.overview.is_open() && !self.overview.is_searching() {
            self.step_view(compositor, self.scroll_rest > 0.0);
            self.scroll_rest = 0.0;
        } else if self.scroll_rest.abs() >= 1.0 && matches!(target, Some(Target::CalendarDay(_))) {
            self.show_month_beside(self.scroll_rest > 0.0);
            self.scroll_rest = 0.0;
        } else if self.scroll_rest.abs() >= 1.0 && self.menu == Some(Menu::Calendar) {
            let count = self.tray.notifications().len();
            self.list_view.scroll(self.scroll_rest > 0.0, count);
            self.scroll_rest = 0.0;
        }
        true
    }

    fn watch_key(&mut self, key: KeyReport) -> bool {
        let is_private = self.lock_screen.is_some() || self.is_asking_permission();
        let monitor = self.key_monitor.as_ref();
        monitor.is_some_and(|monitor| monitor.key(key, is_private))
    }

    fn text_place(&self) -> Option<Rect> {
        let is_covered = self.lock_screen.is_some()
            || self.has_dialog()
            || self.screenshots.is_asking()
            || self.switcher.is_open()
            || self.menu.is_some()
            || self.context_menu.is_some();
        (self.overview.is_open() && !is_covered).then(|| self.overview.caret(self.screen))
    }

    fn text_typed(&mut self, _compositor: &mut Compositor, typed: TypedText) {
        self.overview.type_text(typed);
    }

    fn key(&mut self, compositor: &mut Compositor, press: KeyPress) {
        if let Some(lock_screen) = &mut self.lock_screen {
            let password = lock_screen.key(press);
            self.check_password(compositor, password);
            return;
        }
        if self.screenshots.is_asking() {
            self.screenshots.key(compositor, press);
        } else if self.has_dialog() {
            // The buttons of the question to leave are the only ones the arrows reach.
            if self.dialog.is_some() && self.focus_key(compositor, press) {
                return;
            }
            match press.key {
                Keysym::Escape => self.close_question(),
                Keysym::Return | Keysym::KP_Enter => self.confirm_question(compositor),
                _ => {
                    if let Some(permissions) = self.permissions.as_mut().filter(|permissions| permissions.is_open()) {
                        permissions.key(press);
                    } else if let Some(dialog) = &mut self.entry_dialog {
                        dialog.key(press);
                    } else if let Some(sharing) = &mut self.sharing {
                        sharing.key(press);
                    }
                }
            }
        } else if let Some(menu) = &mut self.context_menu {
            if press.key == Keysym::Escape {
                self.context_menu = None;
            } else if let Some(command) = menu.key(press.key) {
                self.run_menu_command(compositor, command);
            }
        } else if self.switcher.is_open() {
            self.switcher_key(compositor, press.key);
        } else if self.menu.is_some() {
            if press.key == Keysym::Escape {
                self.menu = None;
                self.give_keyboard_back();
            } else {
                self.focus_key(compositor, press);
            }
        } else if self.overview.is_open() {
            self.overview_key(compositor, press);
        } else if press.key == Keysym::Escape || !self.focus_key(compositor, press) {
            self.give_keyboard_back();
        }
    }

    fn action(&mut self, compositor: &mut Compositor, action: ShellAction) {
        // A question comes before everything except locking and the end of what already runs.
        if self.has_dialog()
            && !matches!(
                action,
                ShellAction::Lock
                    | ShellAction::PowerButton
                    | ShellAction::WorkspaceChanged
                    | ShellAction::FinishSwitch
                    | ShellAction::Media(_)
            )
        {
            return;
        }
        // These come without a decision of the user, such as when Alt is let go after Alt and Space.
        let is_by_itself = matches!(
            action,
            ShellAction::WorkspaceChanged | ShellAction::FinishSwitch | ShellAction::Media(_)
        );
        if !is_by_itself {
            self.context_menu = None;
            self.give_keyboard_back();
        }
        match action {
            ShellAction::ToggleOverview => self.super_pressed(Instant::now()),
            ShellAction::ShiftOverview { is_up } => self.shift_overview(is_up),
            ShellAction::Search => {
                self.menu = None;
                self.overview.show(stage::WINDOWS);
            }
            ShellAction::FocusMessage => self.focus_message(),
            ShellAction::OpenPinnedAgain(place) => self.open_pinned_again(compositor, place),
            ShellAction::ShowHelp => self.show_help(compositor),
            ShellAction::ToggleScreenReader => self.toggle_screen_reader(compositor),
            ShellAction::ToggleRotationLock => self.toggle_rotation_lock(),
            ShellAction::ToggleTiling => self.toggle_tiling(true),
            ShellAction::RunOwnCommand(place) => self.run_own_command(compositor, place),
            ShellAction::TurnScreen => self.turn_screen(compositor),
            ShellAction::PowerButton => self.power_button_pressed(),
            ShellAction::SwitchScreens { is_backward, is_held } => {
                self.switch_screens(compositor, is_backward, is_held);
            }
            ShellAction::SwitchLayout { is_backward, is_held } => self.switch_layout(is_backward, is_held),
            ShellAction::SwitchPart { is_backward } => self.switch_part(is_backward),
            ShellAction::Media(key) => self.media_key(key),
            ShellAction::Lock => self.lock(compositor),
            ShellAction::ToggleMessages => self.toggle_menu(Menu::Calendar),
            ShellAction::ToggleSystemMenu => self.toggle_menu(Menu::System),
            ShellAction::RunCommand => {
                self.menu = None;
                self.overview.hide();
                let dialog = RunDialog::new(self.earlier_commands.clone());
                self.entry_dialog = Some(EntryDialog::Run(dialog));
            }
            ShellAction::LogOut => self.ask_to_leave(Ending::LogOut),
            ShellAction::OpenPinned(place) => {
                if let Some(app) = self.dash.pinned(&self.apps).get(place) {
                    self.dash_app_clicked(compositor, *app);
                }
            }
            ShellAction::OpenTerminal => self.open_terminal(compositor),
            ShellAction::Launch(key) => self.launch_for_key(compositor, key),
            ShellAction::ShowKeyboard => {
                if !self.keyboard.is_open() {
                    let strokes = self.keyboard.toggle();
                    screen_keyboard::send(compositor, strokes);
                }
            }
            ShellAction::ToggleAppGrid => self.toggle_overview(stage::APPS),
            ShellAction::SwitchWindows { is_backward } => self.switch_windows(compositor, is_backward),
            // Without a held modifier the time decides, not the end of a press.
            ShellAction::FinishSwitch if self.shortcuts.choice_at.is_some() => {}
            ShellAction::FinishSwitch => self.finish_switch(compositor),
            ShellAction::TakePicture(part) => self.start_picture(compositor, part),
            ShellAction::RecordScreen => self.record_screen(compositor),
            ShellAction::WorkspaceChanged => {
                self.overview.scroll_to_workspace(compositor.workspaces().active());
            }
        }
    }

    fn shortcuts_given(&mut self, _compositor: &mut Compositor) {
        self.level_popup.show(SHORTCUTS_GIVEN, Instant::now());
    }

    fn stopped_answering(&mut self, compositor: &mut Compositor, window: WindowId) {
        // The next click into the window brings the question back.
        if self.has_dialog() || self.screenshots.is_asking() || self.lock_screen.is_some() {
            return;
        }
        let Some(managed) = compositor.window(window) else {
            return;
        };
        let app = self.apps.of_window(&managed.app_id());
        let name = app.map_or_else(|| managed.title(), |app| self.apps.apps()[app].name.clone());
        self.menu = None;
        self.context_menu = None;
        self.stuck_dialog = Some(StuckDialog::new(window, &name));
    }

    fn answers_again(&mut self, window: WindowId) {
        self.stuck_dialog.take_if(|dialog| dialog.window == window);
    }

    fn picture_taken(&mut self, compositor: &mut Compositor, picture: Option<Picture>) {
        self.screenshots.taken(compositor, picture);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONGER_THAN_ANIMATIONS: Duration = Duration::from_millis(600);

    #[test]
    fn an_animation_that_ends_after_painting_gets_a_last_frame() {
        let mut shell = RunomeShell::new(None, Vec::new(), Role::default());
        shell.overview.show(stage::DESKTOP);
        shell.painted_at = Instant::now();
        std::thread::sleep(LONGER_THAN_ANIMATIONS);
        assert!(shell.is_animating());
        shell.painted_at = Instant::now();
        assert!(!shell.is_animating());
    }
}
