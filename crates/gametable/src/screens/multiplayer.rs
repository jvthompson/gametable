//! Peer multiplayer screens. Port of `src/ui/screens/multiplayer.lua` (`host_setup_screen.dart`,
//! `assign_seats_screen.dart`, `game_select_screen.dart`, `host_game_screen.dart`,
//! `join_screen.dart`, `client_game_screen.dart`).
//!
//! GameTable change: Host Setup is a panel on Home rather than its own screen, and the game is
//! Home's active game, so there's no game-select step (`game_select_screen.dart`). The host
//! presses Start Game (or Load a Saved Game) once everyone has joined.
//!
//! The host server is shared by the lobby screens and the game (`Rc<RefCell<…>>`) and pumped from
//! every live screen's `background_update` (at most once a frame), as the original's global
//! network loop did. Discord invites arrive with Phase 11; until then the Discord tab says
//! Discord isn't available, as the original did without its SDK.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::rc::Rc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use gametable_core::dice::DiceRoll;

use crate::table::coin_flip::CoinFlipAnnouncement;
use gametable_core::host_engine::HostEngine;
use gametable_core::json::{JsonObject, JsonValue};
use gametable_core::models::{DeckConfig, GameDefinition, PlayerInfo, PlayerRole, TableState};
use gametable_core::protocol::{DEFAULT_GAME_PORT, WireMessage};
use gametable_core::seat_utils::is_far_mirror_seat;
use gametable_core::session::{DealOptions, Session, SessionEnvironment};
use gametable_core::util::trim_lua_whitespace;
use gametable_core::uuid::new_v4_uuid;

use crate::app::{Frame, Screen, ScreenCommand};
use crate::data::deck_library::load_all_decks_for_game;
use crate::data::deck_store::{DeckStore, ServerDeckStore};
use crate::data::game_library_cache::game_library_now;
use crate::data::image_resolver::merge_local_image_paths;
use crate::data::profile;
use crate::graphics::tessellation::DrawMode;
use crate::net::game_client::{ClientStatus, GameClient};
use crate::net::game_connection::GameConnection;
use crate::net::host_server::HostServer;
use crate::net::netinfo::{LookupProgress, PublicAddressLookup, local_ipv4_addresses};
use crate::net::server_client::{ServerClient, ServerGameChannel, ServerStatus, SharedServer};
use crate::net::server_diagnostics::write_server_diagnostic;
use crate::net::server_models::local_time_label;
use crate::platform::discord;
use crate::screens::load_saved_game::{LoadSavedGame, OnLoaded};
use crate::screens::practice_game::{save_game_dialog, save_table};
use crate::screens::recent_servers::recent_servers_dropdown;
use crate::screens::server::SERVER_LOBBY_MARKER;
use crate::screens::server::login::ServerLogin;
use crate::sound::SoundEffect;
use crate::table::network::{ClientBackend, NetworkHostBackend};
use crate::table::{ChatLine, RoomChat};
use crate::table::{TableEvent, TableOptions, TableScreen};
use crate::ui::components::argb_color;
use crate::ui::draw::TextOptions;
use crate::ui::dropdown::DropdownOptions;
use crate::ui::save_name_dialog::{SaveNameDialog, SaveNameResponse};
use crate::ui::text_field::TextFieldOptions;
use crate::ui::theme::{Weight, fixed};
use crate::ui::widgets::{ButtonOptions, ButtonVariant, Choice};

type SharedHostServer = Rc<RefCell<HostServer>>;
type SharedClient = Rc<RefCell<GameClient>>;
/// What a joined player's game talks to: a peer host or a server room.
pub type SharedConnection = Rc<RefCell<dyn GameConnection>>;

fn color_dot(frame: &mut Frame, x: f32, y: f32, argb: u32) {
    frame.circle(DrawMode::Fill, x + 6.0, y + 6.0, 6.0, argb_color(argb));
}

/// The column's left edge and top for content of `content_height` (`centeredColumn`).
fn centered_column(x: f32, y: f32, width: f32, height: f32, column_width: f32, content_height: f32) -> (f32, f32) {
    ((x + (width - column_width) / 2.0).floor(), (y + 24f32.max((height - content_height) / 2.0)).floor())
}

fn read_avatar_bytes(frame: &Frame) -> Option<Vec<u8>> {
    frame.profile.avatar_path.as_deref().and_then(|path| std::fs::read(path).ok())
}

/// Registers avatar bytes with the image cache: player id -> cache key (`avatarKeys`).
#[derive(Default)]
struct AvatarRegistry {
    registered: HashMap<String, (u64, String)>,
}

impl AvatarRegistry {
    fn keys(&mut self, frame: &mut Frame, bytes_by_id: &HashMap<String, Vec<u8>>) -> HashMap<String, String> {
        let mut keys = HashMap::new();
        for (id, bytes) in bytes_by_id {
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            let hash = hasher.finish();
            let key = match self.registered.get(id) {
                Some((known, key)) if *known == hash => key.clone(),
                _ => {
                    let key = format!("avatar:{id}:{hash:016x}");
                    let _ = frame.images.put_bytes(&key, bytes);
                    self.registered.insert(id.clone(), (hash, key.clone()));
                    key
                }
            };
            keys.insert(id.clone(), key);
        }
        keys
    }
}

// ---------------------------------------------------------------------------
// Host Setup (the lobby)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InviteMode {
    Manual,
    Discord,
}

/// A friend's invite: being sent, or sent.
enum InviteState {
    Sending(discord::Outcome),
    Sent,
}

pub struct HostSetup {
    max_players: usize,
    host_player_id: String,
    server: Option<SharedHostServer>,
    start_error: Option<String>,
    addresses: Vec<String>,
    public_lookup: Option<PublicAddressLookup>,
    mode: InviteMode,
    /// `discordConnecting`: the sign-in and connection in progress.
    discord_connecting: Option<discord::Outcome>,
    discord_error: Option<String>,
    friends: Option<Vec<discord::Friend>>,
    invites: HashMap<u64, InviteState>,
}

impl HostSetup {
    pub fn new(frame: &Frame, max_players: usize) -> HostSetup {
        let host_player_id = new_v4_uuid();
        let host = PlayerInfo::new(
            host_player_id.clone(),
            frame.profile.display_name(),
            PlayerRole::Host,
            frame.profile.color,
        );
        let mut setup = HostSetup {
            max_players,
            host_player_id,
            server: None,
            start_error: None,
            addresses: Vec::new(),
            public_lookup: None,
            mode: InviteMode::Manual,
            discord_connecting: None,
            discord_error: None,
            friends: None,
            invites: HashMap::new(),
        };
        match HostServer::start(host, max_players, read_avatar_bytes(frame), None) {
            Ok(server) => {
                setup.server = Some(Rc::new(RefCell::new(server)));
                setup.addresses = local_ipv4_addresses();
                setup.public_lookup = Some(PublicAddressLookup::start());
            }
            Err(error) => setup.start_error = Some(error),
        }
        setup
    }

    /// `HostSetup:publishHostingPresence`: Rich Presence with a party and join secret, so a
    /// Discord invite (or "Ask to Join" on the host's profile) can connect a friend. Needs the
    /// public address. Repeats are ignored, so this runs every frame.
    fn publish_hosting_presence(&self) {
        let Some(server) = &self.server else { return };
        let server = server.borrow();
        let Some(ip) = &server.public_ip else { return };
        let count = server.roster().len();
        let party = discord::Party {
            party_id: server.party_id.clone(),
            current_size: count as i32,
            max_size: self.max_players as i32,
            join_secret: format!("{ip}:{}", server.port),
        };
        discord::set_playing("a game", count, Some(self.max_players), Some(party));
    }

    /// `HostSetup:openInviteMode`: signs in to Discord the first time Invite mode opens.
    fn open_invite_mode(&mut self, frame: &Frame) {
        if self.friends.is_some() || self.discord_connecting.is_some() {
            return;
        }
        self.discord_error = None;
        let saved = profile::discord_refresh_token(frame.settings).map(str::to_string);
        self.discord_connecting = Some(discord::ensure_authorized_and_connected(saved));
    }

    fn poll_discord(&mut self, frame: &mut Frame) {
        if let Some(outcome) = &self.discord_connecting {
            let result = *outcome.borrow();
            if let Some(ok) = result {
                self.discord_connecting = None;
                if ok {
                    self.friends = Some(discord::fetch_invitable_friends());
                } else {
                    self.discord_error = Some("Couldn't connect to Discord -- try again.".to_string());
                }
            }
        }
        let friends = self.friends.clone().unwrap_or_default();
        self.invites.retain(|user_id, state| {
            let InviteState::Sending(outcome) = state else { return true };
            let result = *outcome.borrow();
            match result {
                None => true,
                Some(true) => {
                    *state = InviteState::Sent;
                    true
                }
                Some(false) => {
                    let name = friends
                        .iter()
                        .find(|friend| friend.user_id == *user_id)
                        .map(|friend| friend.display_name.as_str());
                    frame
                        .ui
                        .toast(&format!("Couldn't send an invite to {} -- try again.", name.unwrap_or("them")), None);
                    false
                }
            }
        });
    }

    fn draw_discord_panel(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32) -> f32 {
        let palette = frame.palette();
        if !discord::is_enabled() {
            let message = "Discord isn't available (the Discord SDK couldn't be loaded). Use Manual IP instead.";
            frame.text(message, x, y, TextOptions::new().width(width).color(palette.on_surface_variant));
            return y + 40.0;
        }
        if self.discord_connecting.is_some() {
            frame.spinner(x + width / 2.0, y + 18.0, 16.0, None);
            frame.text("Connecting to Discord...", x, y + 48.0, TextOptions::new().width(width).centered());
            return y + 76.0;
        }
        if let Some(error) = self.discord_error.clone() {
            frame.text(&error, x, y, TextOptions::new().width(width).color(fixed::RED));
            let options = ButtonOptions::variant(ButtonVariant::Outlined).id("hs:retry");
            if frame.button("Retry", x, y + 28.0, Some(width), None, &options) {
                self.open_invite_mode(frame);
            }
            return y + 28.0 + 52.0;
        }
        let Some(friends) = self.friends.clone() else { return y };
        if friends.is_empty() {
            frame.text("No Discord friends found to invite.", x, y, TextOptions::new().width(width));
            return y + 28.0;
        }
        let mut row_y = y;
        frame.text("Invite a friend:", x, row_y, TextOptions::new().bold());
        row_y += 28.0;
        let (public_ip, port) = match &self.server {
            Some(server) => (server.borrow().public_ip.clone(), server.borrow().port),
            None => (None, 0),
        };
        let ready = public_ip.is_some();
        if !ready {
            let message = if self.public_lookup.is_some() {
                "Looking up public IP..."
            } else {
                "Couldn't determine your public IP."
            };
            frame.text(message, x, row_y, TextOptions::new().size(12.0));
            row_y += 24.0;
        }
        for friend in &friends {
            // An initial-letter avatar, as the original.
            frame.circle(DrawMode::Fill, x + 20.0, row_y + 22.0, 20.0, palette.primary_container);
            let initial = friend
                .display_name
                .chars()
                .next()
                .map_or_else(|| "?".to_string(), |letter| letter.to_uppercase().to_string());
            frame.text(&initial, x, row_y + 2.0, TextOptions::new().width(40.0).middle_of(40.0).centered().bold());
            frame.text(&friend.display_name, x + 52.0, row_y + 2.0, TextOptions::new().width(width - 160.0));
            let status_options = TextOptions::new().size(12.0).color(palette.on_surface_variant);
            frame.text(discord::status_label(friend.status), x + 52.0, row_y + 22.0, status_options);
            match self.invites.get(&friend.user_id) {
                Some(InviteState::Sent) => {
                    let options =
                        TextOptions::new().width(100.0).middle_of(44.0).right().color(palette.on_surface_variant);
                    frame.text("Invite sent", x + width - 100.0, row_y, options);
                }
                state => {
                    let id = format!("hs:invite:{}", friend.user_id);
                    let sending = matches!(state, Some(InviteState::Sending(_)));
                    let options = ButtonOptions::default().id(&id).disabled(!ready || sending);
                    let button_width = frame.button_width("Invite", &options);
                    if frame.button("Invite", x + width - button_width, row_y + 4.0, Some(button_width), None, &options)
                        && ready
                        && port != 0
                    {
                        // `HostSetup:sendInvite`.
                        self.invites
                            .insert(friend.user_id, InviteState::Sending(discord::send_game_invite(friend.user_id)));
                    }
                }
            }
            row_y += 52.0;
        }
        row_y
    }
}

/// What the host panel did this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostSetupResponse {
    Open,
    /// Start Game or Load a Saved Game opened the next screen, which now owns the server: Home
    /// drops the panel without stopping it.
    HandedOff,
}

impl HostSetup {
    /// Stops hosting (the panel's Back, or leaving it for another Home panel).
    pub fn stop(&mut self) {
        if let Some(server) = &self.server {
            server.borrow_mut().stop(None);
        }
        discord::set_idle();
    }

    /// Pumps the server and the public address lookup. Home calls this every frame from its
    /// `background_update`, so players can connect while a dialog is open.
    pub fn update_server(&mut self, frame: &mut Frame) {
        let Some(server) = &self.server else { return };
        server.borrow_mut().update(frame.ui.frame_index());
        if let Some(lookup) = &mut self.public_lookup
            && let LookupProgress::Done(ip) = lookup.poll()
        {
            server.borrow_mut().public_ip = ip;
            self.public_lookup = None;
        }
    }

    /// Discord sign-in and invites, and the hosting Rich Presence.
    pub fn update(&mut self, frame: &mut Frame) {
        self.poll_discord(frame);
        self.publish_hosting_presence();
    }

    fn is_roster_full(&self) -> bool {
        self.server.as_ref().is_some_and(|server| server.borrow().roster().len() >= self.max_players)
    }

    /// Start Game: the hosted game on `game`, with Assign Seats first for 3-4 players.
    fn start_game(&self, frame: &mut Frame, game: &GameDefinition) {
        let Some(server) = self.server.clone() else { return };
        let host_player_id = self.host_player_id.clone();
        let next: Box<dyn Screen> = if self.max_players > 2 {
            Box::new(AssignSeats::new(server, host_player_id, game.clone()))
        } else {
            Box::new(HostGame::new(frame, server, host_player_id, game.clone(), None))
        };
        frame.commands.push(ScreenCommand::Push(next));
    }

    /// Load a Saved Game: the saves of `game` with this roster's player count.
    fn load_saved_game(&self, frame: &mut Frame, game: &GameDefinition) {
        let Some(server) = self.server.clone() else { return };
        let roster = server.borrow().roster();
        let host_player_id = self.host_player_id.clone();
        let on_loaded: OnLoaded = Box::new(move |frame, game, state| {
            Box::new(HostGame::new(frame, server.clone(), host_player_id.clone(), game, Some(state))) as Box<dyn Screen>
        });
        let screen = LoadSavedGame::for_game(frame, game.clone(), roster, on_loaded);
        frame.commands.push(ScreenCommand::Push(Box::new(screen)));
    }

    /// Draws the panel in a column `width` wide; returns the height used. Start Game and Load a
    /// Saved Game open `game` once every player has joined.
    pub fn draw(
        &mut self,
        frame: &mut Frame,
        column_x: f32,
        top_y: f32,
        column_width: f32,
        game: &GameDefinition,
    ) -> (f32, HostSetupResponse) {
        let palette = frame.palette();
        let mut row_y = top_y;
        let Some(server) = self.server.clone() else {
            let message = format!("Failed to start hosting: {}", self.start_error.clone().unwrap_or_default());
            let options = TextOptions::new().width(column_width).color(fixed::RED);
            frame.text(&message, column_x, row_y, options);
            return (frame.text_height(&message, column_width, 14.0, Weight::Regular), HostSetupResponse::Open);
        };
        let roster = server.borrow().roster();
        let (port, public_ip, upnp_mapped) = {
            let server = server.borrow();
            (server.port, server.public_ip.clone(), server.upnp_mapped)
        };
        let choices =
            [Choice::new(InviteMode::Manual, "Manual IP"), Choice::new(InviteMode::Discord, "Invite via Discord")];
        let mode = frame.segmented("hs:mode", column_x, row_y, column_width, &choices, self.mode, None, false);
        if mode != self.mode {
            self.mode = mode;
            if mode == InviteMode::Discord {
                self.open_invite_mode(frame);
            }
        }
        row_y += 56.0;
        if self.mode == InviteMode::Manual {
            frame.text("Same network (LAN):", column_x, row_y, TextOptions::new().bold());
            row_y += 26.0;
            if self.addresses.is_empty() {
                let message = "No network interfaces found -- try 127.0.0.1 for same-machine testing.";
                frame.text(message, column_x, row_y, TextOptions::new().width(column_width));
                row_y += 40.0;
            } else {
                for address in &self.addresses {
                    frame.text(&format!("{address} : {port}"), column_x, row_y, TextOptions::new().size(16.0));
                    row_y += 24.0;
                }
            }
            row_y += 16.0;
            frame.text("Over the internet:", column_x, row_y, TextOptions::new().bold());
            row_y += 26.0;
            if self.public_lookup.is_some() {
                frame.text("Looking up public IP...", column_x, row_y, TextOptions::new());
                row_y += 24.0;
            } else if let Some(ip) = public_ip {
                frame.text(&format!("{ip} : {port}"), column_x, row_y, TextOptions::new().size(16.0));
                row_y += 24.0;
                let message = match upnp_mapped {
                    None => "Setting up automatic port-forwarding (UPnP)...",
                    Some(true) => "Port automatically forwarded on your router (UPnP).",
                    Some(false) => {
                        "Couldn't automatically forward this port (UPnP unavailable) -- forward it to this PC on your router."
                    }
                };
                let options = TextOptions::new().size(12.0).color(palette.on_surface_variant).width(column_width);
                frame.text(message, column_x, row_y, options);
                row_y += frame.text_height(message, column_width, 12.0, Weight::Regular) + 12.0;
            } else {
                let message = "Couldn't determine your public IP -- check your internet connection.";
                frame.text(message, column_x, row_y, TextOptions::new().width(column_width));
                row_y += 40.0;
            }
        } else {
            row_y = self.draw_discord_panel(frame, column_x, row_y, column_width);
        }
        row_y += 24.0;
        frame.text("Players:", column_x, row_y, TextOptions::new().bold());
        row_y += 28.0;
        for player in &roster {
            color_dot(frame, column_x, row_y + 4.0, player.color);
            frame.text(&player.name, column_x + 20.0, row_y, TextOptions::new());
            row_y += 28.0;
        }
        row_y += 16.0;
        let waiting = self.max_players.saturating_sub(roster.len());
        if waiting > 0 {
            let message = format!("Waiting for {waiting} more player{}...", if waiting == 1 { "" } else { "s" });
            frame.spinner(column_x + 10.0, row_y + 10.0, 8.0, None);
            let options = TextOptions::new().width(column_width - 28.0).color(palette.on_surface_variant);
            frame.text(&message, column_x + 28.0, row_y, options);
            row_y += 20.0 + 16.0;
        }
        let ready = self.is_roster_full();
        let mut response = HostSetupResponse::Open;
        let start_options = ButtonOptions::variant(ButtonVariant::Filled).id("hs:start").disabled(!ready);
        if frame.button("Start Game", column_x, row_y, Some(column_width), Some(48.0), &start_options) {
            self.start_game(frame, game);
            response = HostSetupResponse::HandedOff;
        }
        row_y += 48.0 + 8.0;
        let load_options =
            ButtonOptions::variant(ButtonVariant::Text).icon("folder_open").id("hs:load").disabled(!ready);
        if frame.button("Load a Saved Game...", column_x, row_y, Some(column_width), Some(40.0), &load_options) {
            self.load_saved_game(frame, game);
            response = HostSetupResponse::HandedOff;
        }
        row_y += 40.0;
        (row_y - top_y, response)
    }
}

// ---------------------------------------------------------------------------
// Assign Seats (3-4 players)
// ---------------------------------------------------------------------------

pub struct AssignSeats {
    server: SharedHostServer,
    host_player_id: String,
    order: Vec<PlayerInfo>,
    /// The active game, opened by Start.
    game: GameDefinition,
}

impl AssignSeats {
    pub fn new(server: SharedHostServer, host_player_id: String, game: GameDefinition) -> AssignSeats {
        let order = server.borrow().roster();
        AssignSeats { server, host_player_id, order, game }
    }

    fn labels(&self) -> Vec<String> {
        match self.order.len() {
            3 => vec![
                "Seat 1 -- alone at the bottom on their own screen".to_string(),
                "Seat 2 -- top-left".to_string(),
                "Seat 3 -- top-right".to_string(),
            ],
            4 => vec![
                "Seat 1 -- bottom-left".to_string(),
                "Seat 2 -- bottom-right".to_string(),
                "Seat 3 -- top-left".to_string(),
                "Seat 4 -- top-right".to_string(),
            ],
            count => (1..=count).map(|seat| format!("Seat {seat}")).collect(),
        }
    }

    fn preview_row(frame: &mut Frame, players: &[PlayerInfo], x: f32, y: f32, width: f32) {
        let widths: Vec<f32> =
            players.iter().map(|player| frame.text_width(&player.name, 14.0, Weight::Regular) + 24.0).collect();
        let mut row_x = x + (width - widths.iter().sum::<f32>()) / 2.0;
        for (player, player_width) in players.iter().zip(widths) {
            color_dot(frame, row_x + player_width / 2.0 - 18.0, y, player.color);
            frame.text(&player.name, row_x, y + 16.0, TextOptions::new().width(player_width).centered());
            row_x += player_width;
        }
    }
}

impl Screen for AssignSeats {
    fn title(&self) -> String {
        "Assign Seats".to_string()
    }

    fn on_back(&mut self, frame: &mut Frame) {
        self.server.borrow_mut().stop(Some("hostLeft"));
        frame.commands.push(ScreenCommand::Pop);
    }

    fn background_update(&mut self, frame: &mut Frame, _dt: f32) {
        self.server.borrow_mut().update(frame.ui.frame_index());
    }

    fn draw(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        let palette = frame.palette();
        let column_width = (width - 48.0).min(480.0);
        let count = self.order.len();
        let content = 160.0 + 24.0 + count as f32 * 60.0 + 24.0 + 48.0;
        let (column_x, mut row_y) = centered_column(x, y, width, height, column_width, content);
        // A table preview: top row, shared table, bottom row.
        let (top, bottom): (Vec<PlayerInfo>, Vec<PlayerInfo>) = if count == 4 {
            (self.order[2..4].to_vec(), self.order[0..2].to_vec())
        } else {
            (self.order.iter().skip(1).cloned().collect(), self.order.iter().take(1).cloned().collect())
        };
        frame.outline_rect(column_x + 0.5, row_y + 0.5, column_width - 1.0, 159.0, 8.0, palette.outline_variant, 1.0);
        AssignSeats::preview_row(frame, &top, column_x, row_y + 16.0, column_width);
        let options = TextOptions::new().width(column_width).centered().color(palette.on_surface_variant);
        frame.text("(shared table)", column_x, row_y + 64.0, options);
        AssignSeats::preview_row(frame, &bottom, column_x, row_y + 106.0, column_width);
        row_y += 160.0 + 24.0;
        let labels = self.labels();
        for (seat, label) in labels.iter().enumerate().take(count) {
            frame.text(label, column_x, row_y, TextOptions::new().width(column_width - 220.0).middle_of(48.0));
            let choices: Vec<Choice<String>> =
                self.order.iter().map(|player| Choice::new(player.id.clone(), player.name.clone())).collect();
            let current = self.order[seat].id.clone();
            let picked = frame.dropdown(
                &format!("seat:{}", seat + 1),
                column_x + column_width - 200.0,
                row_y,
                200.0,
                &choices,
                current.clone(),
                &DropdownOptions::default(),
            );
            if picked != current
                && let Some(other) = self.order.iter().position(|player| player.id == picked)
            {
                self.order.swap(seat, other);
            }
            row_y += 60.0;
        }
        row_y += 24.0;
        if frame.button("Start", column_x, row_y, Some(column_width), Some(48.0), &ButtonOptions::default()) {
            self.server.borrow_mut().set_seat_order(self.order.iter().map(|player| player.id.clone()).collect());
            let next = HostGame::new(frame, self.server.clone(), self.host_player_id.clone(), self.game.clone(), None);
            frame.commands.push(ScreenCommand::Replace(Box::new(next)));
        }
    }
}

// ---------------------------------------------------------------------------
// Shared decks
// ---------------------------------------------------------------------------

/// Shared zones with a `deckName` load that deck from the library by name.
pub fn resolve_shared_deck_configs(frame: &Frame, game: &GameDefinition) -> HashMap<String, DeckConfig> {
    let wanted =
        |zone: &&gametable_core::models::ZoneDefinition| zone.shared && !zone.standard_deck && zone.deck_name.is_some();
    if !game.zones.iter().any(|zone| wanted(&zone)) {
        return HashMap::new();
    }
    let decks_folder = frame.paths.decks_folder(frame.settings).to_string_lossy().into_owned();
    let by_name: HashMap<String, DeckConfig> = load_all_decks_for_game(&decks_folder, game)
        .entries
        .into_iter()
        .map(|entry| (entry.display_name, entry.deck))
        .collect();
    game.zones
        .iter()
        .filter(wanted)
        .filter_map(|zone| Some((zone.id.clone(), by_name.get(zone.deck_name.as_deref()?)?.clone())))
        .collect()
}

// ---------------------------------------------------------------------------
// The host's game
// ---------------------------------------------------------------------------

pub struct HostGame {
    table: TableScreen,
    server: SharedHostServer,
    save_dialog: Option<SaveNameDialog>,
    avatars: AvatarRegistry,
    avatar_revision: Option<u64>,
    entered: bool,
}

impl HostGame {
    /// `HostGame.new(opts)`: sends everyone the game, deals (or resumes a save) and starts serving.
    pub fn new(
        frame: &Frame,
        server: SharedHostServer,
        host_player_id: String,
        game: GameDefinition,
        loaded_state: Option<TableState>,
    ) -> HostGame {
        server.borrow_mut().broadcast_message("gameData", game.to_json(), None);
        let session = match loaded_state {
            Some(state) => {
                let resume_at = state.log.last().map(|entry| entry.elapsed_milliseconds);
                let mut session =
                    Session::new(game.clone(), host_player_id.clone(), state, false, SessionEnvironment::system());
                if let Some(elapsed) = resume_at {
                    session.resume_log_clock(elapsed);
                }
                session
            }
            None => {
                let shared = resolve_shared_deck_configs(frame, &game);
                let empty = HashMap::new();
                let options = DealOptions {
                    game: game.clone(),
                    players: server.borrow().roster(),
                    local_player_id: host_player_id.clone(),
                    deck_configs_by_player_id: Some(&empty),
                    shared_deck_configs_by_zone_id: Some(&shared),
                    is_local_practice: false,
                };
                Session::deal_from_zones(options, SessionEnvironment::system())
            }
        };
        let players = session.state().players.clone();
        let seat = players.iter().position(|player| player.id == host_player_id).unwrap_or(0);
        let is_mirrored = !game.same_orientation_for_all && is_far_mirror_seat(seat, players.len());
        let engine = HostEngine::new(session, host_player_id, None);
        let backend = NetworkHostBackend::new(engine, server.clone());
        let options = TableOptions {
            backend: Box::new(backend),
            is_mirrored,
            local_avatar_path: frame.profile.avatar_path.clone(),
            avatar_keys: HashMap::new(),
            leave_button_label: "End Game".to_string(),
            leave_confirmation_message: "End the game for everyone? Every connected player will be disconnected -- \
                                         you can start a new session any time."
                .to_string(),
            can_save_game: game.folder_path.is_some(),
            can_kick_players: true,
            can_load_scenario: true,
            collection_mode: false,
            spectator: false,
            deck_store: None,
        };
        HostGame {
            table: TableScreen::new(options),
            server,
            save_dialog: None,
            avatars: AvatarRegistry::default(),
            avatar_revision: None,
            entered: false,
        }
    }

    /// `HostGame:publishPresence`: with a join party once the public address is known, so
    /// friends can join from Discord (repeats are ignored).
    fn publish_presence(&self) {
        let (connected, total) = self.table.player_counts();
        let server = self.server.borrow();
        let party = server.public_ip.as_ref().map(|ip| discord::Party {
            party_id: server.party_id.clone(),
            current_size: connected as i32,
            max_size: total as i32,
            join_secret: format!("{ip}:{}", server.port),
        });
        discord::set_playing(&self.table.game().name, connected, Some(total), party);
    }
}

impl Screen for HostGame {
    fn title(&self) -> String {
        self.table.game().name.clone()
    }

    fn shows_back(&self) -> bool {
        false
    }

    fn forces_light_theme(&self) -> bool {
        true
    }

    fn quit(&mut self, _frame: &mut Frame) -> bool {
        self.server.borrow_mut().stop(Some("hostLeft"));
        false
    }

    fn update(&mut self, frame: &mut Frame, dt: f32) {
        let revision = self.server.borrow().avatar_revision;
        if self.avatar_revision != Some(revision) {
            self.avatar_revision = Some(revision);
            let bytes = self.server.borrow().avatars_by_player_id();
            let keys = self.avatars.keys(frame, &bytes);
            self.table.set_avatar_keys(keys);
        }
        self.table.update(frame, dt);
        self.publish_presence();
    }

    fn leave(&mut self, _frame: &mut Frame) {
        discord::set_idle();
    }

    fn draw(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        if !self.entered {
            self.entered = true;
            self.table.enter(frame);
        }
        self.table.draw(frame, x, y, width, height);
        for event in self.table.take_events() {
            match event {
                TableEvent::LeaveGame => {
                    self.server.borrow_mut().stop(Some("hostLeft"));
                    frame.commands.push(ScreenCommand::PopToHome(Some("You ended the game.".to_string())));
                }
                TableEvent::SaveGame => self.save_dialog = save_game_dialog(self.table.game()),
                TableEvent::KickPlayer(player_id) => self.server.borrow_mut().kick(&player_id),
            }
        }
        if let Some(dialog) = &mut self.save_dialog {
            match dialog.show(frame, None) {
                SaveNameResponse::Open => {}
                SaveNameResponse::Cancelled => self.save_dialog = None,
                SaveNameResponse::Save(name) => {
                    self.save_dialog = None;
                    save_table(frame, &self.table, &name);
                }
            }
        }
    }

    fn key_pressed(&mut self, frame: &mut Frame, key: &'static str, is_repeat: bool) {
        self.table.key_pressed(frame, key, is_repeat);
    }
}

// ---------------------------------------------------------------------------
// Join
// ---------------------------------------------------------------------------

pub struct Join {
    host_text: String,
    port_text: String,
    auto_connect: bool,
    client: Option<SharedClient>,
    recent_open: bool,
    navigated: bool,
    connect_on_first_frame: bool,
}

impl Join {
    /// `Join.new(opts)`: with an address and `auto_connect` it connects straight away.
    pub fn new(host: Option<&str>, port: Option<u16>, auto_connect: bool) -> Join {
        Join {
            host_text: host.unwrap_or("").to_string(),
            port_text: port.unwrap_or(DEFAULT_GAME_PORT).to_string(),
            auto_connect,
            client: None,
            recent_open: false,
            navigated: false,
            connect_on_first_frame: auto_connect,
        }
    }

    fn host_and_port(&self) -> (String, u16) {
        let host = trim_lua_whitespace(&self.host_text);
        let host = if host.is_empty() { "127.0.0.1".to_string() } else { host.to_string() };
        let port = trim_lua_whitespace(&self.port_text).parse().unwrap_or(DEFAULT_GAME_PORT);
        (host, port)
    }

    fn connect(&mut self, frame: &Frame) {
        let (host, port) = self.host_and_port();
        let host_key = format!("{host}:{port}");
        let mut client = GameClient::new();
        let rejoin = profile::reconnect_player_id_for(frame.settings, &host_key).map(str::to_string);
        client.connect(
            &host,
            port,
            &frame.profile.display_name(),
            frame.profile.color,
            read_avatar_bytes(frame),
            rejoin,
        );
        self.client = Some(Rc::new(RefCell::new(client)));
    }
}

impl Screen for Join {
    fn title(&self) -> String {
        if self.auto_connect { "Joining...".to_string() } else { "Join Game".to_string() }
    }

    fn on_back(&mut self, frame: &mut Frame) {
        if let Some(client) = &self.client {
            client.borrow_mut().disconnect();
        }
        frame.commands.push(ScreenCommand::Pop);
    }

    fn background_update(&mut self, _frame: &mut Frame, _dt: f32) {
        if let Some(client) = &self.client {
            client.borrow_mut().update();
        }
    }

    fn update(&mut self, frame: &mut Frame, _dt: f32) {
        if std::mem::take(&mut self.connect_on_first_frame) {
            self.connect(frame);
        }
        let Some(client) = self.client.clone() else { return };
        if self.navigated {
            return;
        }
        let (host, port) = self.host_and_port();
        let status = client.borrow().status;
        if status == ClientStatus::Server {
            // A GameTable server: its sign-in screen takes over the connection.
            self.navigated = true;
            profile::add_recent_server(frame.settings, &host, f64::from(port));
            let (connection, info) = {
                let mut client = client.borrow_mut();
                (client.connection.take(), client.server_info.clone().unwrap_or(JsonValue::Null))
            };
            if let Some(connection) = connection {
                let server = Rc::new(RefCell::new(ServerClient::adopt(connection, &host, port, &info)));
                write_server_diagnostic(frame.paths.save_folder(), &format!("connected to {host}:{port}"));
                let screen = ServerLogin::new(frame, server);
                frame.commands.push(ScreenCommand::Replace(Box::new(screen)));
            }
            return;
        }
        let assigned = client.borrow().assigned_player_id.clone();
        if status == ClientStatus::Connected
            && let Some(player_id) = assigned
        {
            self.navigated = true;
            profile::save_reconnect(frame.settings, &format!("{host}:{port}"), &player_id);
            profile::add_recent_server(frame.settings, &host, f64::from(port));
            let game = ClientGame::new(frame, client, player_id);
            frame.commands.push(ScreenCommand::Replace(Box::new(game)));
        }
    }

    fn draw(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        let column_width = (width - 48.0).min(360.0);
        let (column_x, row_y) = centered_column(x, y, width, height, column_width, 48.0 + 12.0 + 48.0 + 24.0 + 48.0);
        let status = self.client.as_ref().map_or(ClientStatus::Idle, |client| client.borrow().status);
        if status == ClientStatus::Idle {
            let recent = profile::recent_servers(frame.settings);
            let host_options = TextFieldOptions {
                hint: Some("e.g. 192.168.1.42 -- blank = 127.0.0.1"),
                autofocus: true,
                trailing_width: if recent.is_empty() { 0.0 } else { 36.0 },
                ..TextFieldOptions::label("Host or server IP address")
            };
            let host_field =
                frame.text_field("join:ip", column_x, row_y, column_width, &mut self.host_text, &host_options);
            if !recent.is_empty()
                && let Some(server) = recent_servers_dropdown(
                    frame,
                    "join:recent",
                    &recent,
                    column_x,
                    row_y,
                    column_width,
                    &mut self.recent_open,
                )
            {
                self.host_text = server.host;
                self.port_text = server.port.to_string();
            }
            let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
            let port_options = TextFieldOptions { filter: Some(&digits), ..TextFieldOptions::label("Port") };
            let port_field =
                frame.text_field("join:port", column_x, row_y + 60.0, column_width, &mut self.port_text, &port_options);
            let connect = frame.button(
                "Connect",
                column_x,
                row_y + 132.0,
                Some(column_width),
                Some(48.0),
                &ButtonOptions::default(),
            );
            if connect || host_field.submitted || port_field.submitted {
                self.connect(frame);
            }
            return;
        }
        let Some(client) = self.client.clone() else { return };
        let client = client.borrow();
        match status {
            ClientStatus::Connecting => {
                frame.spinner(column_x + column_width / 2.0, row_y + 20.0, 16.0, None);
                frame.text("Connecting...", column_x, row_y + 52.0, TextOptions::new().width(column_width).centered());
            }
            ClientStatus::Connected => {
                let message = format!(
                    "{}{}!",
                    if client.reconnected { "Reconnected to " } else { "Connected to " },
                    client.opponent_name.as_deref().unwrap_or("host")
                );
                let options = TextOptions::new().width(column_width).centered().bold().color(frame.palette().primary);
                frame.text(&message, column_x, row_y, options);
            }
            ClientStatus::Failed => {
                let message = format!("Failed to connect: {}", client.error_message.clone().unwrap_or_default());
                frame.text(
                    &message,
                    column_x,
                    row_y,
                    TextOptions::new().width(column_width).centered().color(fixed::RED),
                );
                let options = ButtonOptions::variant(ButtonVariant::Outlined);
                let button_width = frame.button_width("Try again", &options);
                let button_y = row_y + frame.text_height(&message, column_width, 14.0, Weight::Regular) + 16.0;
                drop(client);
                if frame.button(
                    "Try again",
                    column_x + (column_width - button_width) / 2.0,
                    button_y,
                    Some(button_width),
                    None,
                    &options,
                ) {
                    self.client = None;
                }
            }
            _ => {
                let message = match client.disconnect_reason.as_deref() {
                    Some("seatUnavailable") => {
                        "This game is already in progress and your seat couldn't be found. Make sure you're reconnecting \
                         to the same host."
                    }
                    Some("versionMismatch") => "That GameTable server needs a different version of GameTable.",
                    Some("serverRequiresUpdate") => "That GameTable server needs a newer version of GameTable.",
                    Some("serverShuttingDown") => {
                        "That GameTable server is shutting down and isn't accepting connections."
                    }
                    _ => "Disconnected from host.",
                };
                frame.text(
                    message,
                    column_x,
                    row_y,
                    TextOptions::new().width(column_width).centered().color(fixed::RED),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// A joined player's game
// ---------------------------------------------------------------------------

fn disconnect_message(reason: Option<&str>) -> &'static str {
    match reason {
        Some("kicked") => "You were removed from the game by the host.",
        Some("hostLeft") => "The host ended the game.",
        Some("seatUnavailable") => {
            "This game is already in progress and your seat couldn't be found. Make sure you're reconnecting to the \
             same host."
        }
        _ => "Disconnected from host.",
    }
}

/// What a GameTable server game adds to [`ClientGame`] (the original's `opts` from
/// `server/common.lua`'s `gameScreen`).
pub struct ServerGameContext {
    pub server: SharedServer,
    /// The downloaded copy of the game (its image paths are used for the table).
    pub local_game: GameDefinition,
    pub spectator: bool,
    /// The room's creator may load scenarios (the server is the authority, not a host).
    pub is_room_owner: bool,
    pub collection_mode: bool,
}

/// The game a `gameData` reference names, built from the copy this machine downloaded (`downloaded_hash` is
/// that copy's manifest hash), or `None` when the copy is another game or another version of it.
fn game_from_reference(
    reference: &JsonValue,
    downloaded_hash: Option<&str>,
    downloaded_game: &GameDefinition,
) -> Option<GameDefinition> {
    let game_id = reference.get("id")?.as_str()?;
    let manifest_hash = reference.get("manifestHash")?.as_str()?;
    if downloaded_hash != Some(manifest_hash) || downloaded_game.id != game_id {
        return None;
    }
    // The same game as the whole-game message would give, built from the downloaded copy.
    Some(merge_local_image_paths(downloaded_game, downloaded_game))
}

/// The server room's chat for the table's chat panel.
struct ServerRoomChat {
    server: SharedServer,
}

impl RoomChat for ServerRoomChat {
    fn lines(&self) -> Vec<ChatLine> {
        self.server
            .borrow()
            .room_chat
            .iter()
            // A flip shows as the tossed coin and then in the game log; its chat line would give
            // the result away before the coin lands.
            .filter(|line| line.coin_flip.is_none())
            .map(|line| ChatLine {
                time_label: local_time_label(line.at),
                name: line.name.clone(),
                text: line.text.clone(),
            })
            .collect()
    }

    fn send(&mut self, text: &str) {
        let mut server = self.server.borrow_mut();
        let mut payload = JsonObject::new().with("text", text);
        if let Some(room_id) = server.room_id.clone() {
            payload.insert("roomId", room_id);
        }
        server.send("chatSend", payload.into());
    }

    fn take_new_dice_rolls(&mut self) -> Vec<(String, DiceRoll)> {
        std::mem::take(&mut self.server.borrow_mut().room_dice_rolls)
    }

    fn take_new_coin_flips(&mut self) -> Vec<CoinFlipAnnouncement> {
        std::mem::take(&mut self.server.borrow_mut().room_coin_flips)
    }
}

pub struct ClientGame {
    client: SharedConnection,
    server: Option<ServerGameContext>,
    local_player_id: String,
    roster: Vec<PlayerInfo>,
    max_players: usize,
    avatar_bytes: HashMap<String, Vec<u8>>,
    avatar_keys: HashMap<String, String>,
    avatars: AvatarRegistry,
    game: Option<GameDefinition>,
    table: Option<TableScreen>,
    navigated_home: bool,
    entered: bool,
    /// Replay the cached messages on the first update (they need the frame).
    replay_pending: bool,
}

impl ClientGame {
    pub fn new(_frame: &Frame, client: SharedConnection, local_player_id: String) -> ClientGame {
        ClientGame {
            client,
            server: None,
            local_player_id,
            roster: Vec::new(),
            max_players: 2,
            avatar_bytes: HashMap::new(),
            avatar_keys: HashMap::new(),
            avatars: AvatarRegistry::default(),
            game: None,
            table: None,
            navigated_home: false,
            entered: false,
            replay_pending: true,
        }
    }

    /// A GameTable server game: the room's channel on an already-joined server.
    pub fn for_server(frame: &Frame, context: ServerGameContext) -> ClientGame {
        // Spectators watch under the id the server filters for them.
        let local_player_id = {
            let server = context.server.borrow();
            if context.spectator { format!("spectator:{}", server.my_id()) } else { server.my_id().to_string() }
        };
        let channel: SharedConnection = Rc::new(RefCell::new(ServerGameChannel { server: context.server.clone() }));
        ClientGame { server: Some(context), ..ClientGame::new(frame, channel, local_player_id) }
    }

    /// `ClientGame:returnHome(message)`: a server game leaves the room and returns to the lobby
    /// (or Home when the server is gone).
    fn return_home(&mut self, frame: &mut Frame, message: &str) {
        if self.navigated_home {
            return;
        }
        self.navigated_home = true;
        self.client.borrow_mut().close();
        let Some(context) = &self.server else {
            frame.commands.push(ScreenCommand::PopToHome(Some(message.to_string())));
            return;
        };
        let mut server = context.server.borrow_mut();
        if server.room_id.is_some() {
            server.request_ignored("roomLeave", JsonObject::new());
        }
        server.room_id = None;
        server.spectating = false;
        server.close_channel();
        if server.status != ServerStatus::Connected {
            frame.commands.push(ScreenCommand::PopToHome(Some(message.to_string())));
        } else {
            let message = (!context.spectator).then(|| message.to_string());
            frame.commands.push(ScreenCommand::PopTo { marker: SERVER_LOBBY_MARKER, message });
        }
    }

    /// The game a `gameData` reference names (`{"id", "manifestHash"}`), when the copy this machine
    /// downloaded from the server is that very version.
    fn game_named_by_reference(&self, reference: &JsonValue) -> Option<GameDefinition> {
        let context = self.server.as_ref()?;
        let game_id = reference.get("id")?.as_str()?;
        let downloaded_hash = context.server.borrow().loaded_games.get(game_id).map(|(hash, _)| hash.clone());
        game_from_reference(reference, downloaded_hash.as_deref(), &context.local_game)
    }

    /// Uses this machine's own image paths for the host's game (none where a card is missing).
    fn resolve_local_images(&self, frame: &Frame, remote: GameDefinition) -> GameDefinition {
        if let Some(context) = &self.server {
            return merge_local_image_paths(&remote, &context.local_game);
        }
        let library = frame.paths.games_folder(frame.settings).to_string_lossy().into_owned();
        if !Path::new(&library).is_dir() {
            return remote;
        }
        match game_library_now(&library).game_by_id(&remote.id) {
            Some(local) => merge_local_image_paths(&remote, local),
            None => remote,
        }
    }

    fn is_mirrored(&self) -> bool {
        let Some(table) = &self.table else { return false };
        if table.game().same_orientation_for_all {
            return false;
        }
        let players = &table.backend().session().state().players;
        if players.len() < 2 {
            return true;
        }
        players
            .iter()
            .position(|player| player.id == self.local_player_id)
            .is_none_or(|seat| is_far_mirror_seat(seat, players.len()))
    }

    fn handle_message(&mut self, frame: &mut Frame, message: WireMessage) {
        let payload = &message.payload;
        match message.message_type.as_str() {
            "lobbyRosterUpdate" => {
                self.roster = payload
                    .get("players")
                    .and_then(JsonValue::as_array)
                    .map(|players| players.iter().filter_map(|player| PlayerInfo::from_json(player).ok()).collect())
                    .unwrap_or_default();
                if let Some(max_players) = payload.get("maxPlayers").and_then(JsonValue::as_f64) {
                    self.max_players = max_players as usize;
                }
                self.avatar_bytes = payload
                    .get("avatars")
                    .and_then(JsonValue::as_object)
                    .map(|avatars| {
                        avatars
                            .iter()
                            .filter_map(|(id, text)| Some((id.clone(), BASE64.decode(text.as_str()?).ok()?)))
                            .collect()
                    })
                    .unwrap_or_default();
                self.avatar_keys = self.avatars.keys(frame, &self.avatar_bytes);
                if let Some(table) = &mut self.table {
                    table.set_avatar_keys(self.avatar_keys.clone());
                }
            }
            "gameData" => {
                let game = if let Some(reference) = payload.get("gameRef") {
                    match self.game_named_by_reference(reference) {
                        Some(game) => game,
                        None => {
                            // Not the copy this machine downloaded: ask for the whole game.
                            self.client.borrow_mut().send("requestGameData", JsonValue::Object(JsonObject::new()));
                            return;
                        }
                    }
                } else {
                    let Ok(game) = GameDefinition::from_json(payload) else { return };
                    self.resolve_local_images(frame, game)
                };
                if let Some(table) = &mut self.table {
                    table.replace_game(game.clone());
                }
                self.game = Some(game);
            }
            "cardDragPreview" | "cardDragPreviewEnd" | "arrowDragPreview" | "arrowDragPreviewEnd" => {
                let Some(table) = &mut self.table else { return };
                let session = table.backend_mut().session_mut();
                let player_id = payload.get("playerId").and_then(JsonValue::as_str).unwrap_or("").to_string();
                let number = |key: &str| payload.get(key).and_then(JsonValue::as_f64).unwrap_or(0.0);
                match message.message_type.as_str() {
                    "cardDragPreview" => {
                        let instance_ids = payload
                            .get("instanceIds")
                            .and_then(JsonValue::as_array)
                            .map(|ids| ids.iter().filter_map(|id| id.as_str().map(str::to_string)).collect())
                            .unwrap_or_default();
                        let preview = gametable_core::session::CardDragPreview {
                            player_id: player_id.clone(),
                            instance_ids,
                            fraction_x: number("fx"),
                            fraction_y: number("fy"),
                        };
                        session.card_drag_previews.insert(player_id, preview);
                    }
                    "cardDragPreviewEnd" => {
                        session.card_drag_previews.remove(&player_id);
                    }
                    "arrowDragPreview" => {
                        let preview = gametable_core::session::ArrowDragPreview {
                            player_id: player_id.clone(),
                            fraction_x: number("fx"),
                            fraction_y: number("fy"),
                            fraction_x2: number("fx2"),
                            fraction_y2: number("fy2"),
                        };
                        session.arrow_drag_previews.insert(player_id, preview);
                    }
                    _ => {
                        session.arrow_drag_previews.remove(&player_id);
                    }
                }
            }
            "tablePing" => {
                let Some(table) = &mut self.table else { return };
                let number = |key: &str| payload.get(key).and_then(JsonValue::as_f64);
                let (Some(fraction_x), Some(fraction_y)) = (number("fx"), number("fy")) else { return };
                let player_id = payload.get("playerId").and_then(JsonValue::as_str).unwrap_or("").to_string();
                let ping = gametable_core::session::TablePing { player_id, fraction_x, fraction_y };
                table.backend_mut().session_mut().queue_table_ping_to_show(ping);
            }
            "cardRevealed" => {
                let Some(table) = &mut self.table else { return };
                if let Some(reveal) = gametable_core::card_reveal::CardReveal::from_json(payload) {
                    table.backend_mut().session_mut().queue_card_reveal_to_show(reveal);
                }
            }
            "fullState" => {
                let Ok(state) = TableState::from_json(payload) else { return };
                match &mut self.table {
                    Some(table) => table.backend_mut().session_mut().apply_remote_state(state),
                    None => {
                        let Some(game) = self.game.clone() else { return };
                        let session = Session::new(
                            game,
                            self.local_player_id.clone(),
                            state,
                            false,
                            SessionEnvironment::system(),
                        );
                        let server = self.server.as_ref();
                        let leave_message = match server {
                            Some(context) if context.spectator => "Stop watching this game?",
                            Some(_) => {
                                "Leave the game? Your seat is kept, so you can rejoin from the lobby while the game \
                                 is running."
                            }
                            None => {
                                "Leave the game? If the host is still hosting, you can rejoin in the same seat later."
                            }
                        };
                        let deck_store = server.map(|context| {
                            let folder = frame.paths.decks_folder(frame.settings).to_string_lossy().into_owned();
                            Box::new(ServerDeckStore::new(context.server.clone(), folder)) as Box<dyn DeckStore>
                        });
                        let options = TableOptions {
                            backend: Box::new(ClientBackend { session, client: self.client.clone() }),
                            is_mirrored: false,
                            local_avatar_path: frame.profile.avatar_path.clone(),
                            avatar_keys: self.avatar_keys.clone(),
                            leave_button_label: "Leave Game".to_string(),
                            leave_confirmation_message: leave_message.to_string(),
                            can_save_game: false,
                            can_kick_players: false,
                            can_load_scenario: server.is_some_and(|context| context.is_room_owner),
                            collection_mode: server.is_some_and(|context| context.collection_mode),
                            spectator: server.is_some_and(|context| context.spectator),
                            deck_store,
                        };
                        let mut table = TableScreen::new(options);
                        if let Some(context) = server {
                            // Rolls and flips made in the waiting room were seen there; the table
                            // shows new ones.
                            context.server.borrow_mut().room_dice_rolls.clear();
                            context.server.borrow_mut().room_coin_flips.clear();
                            table.set_room_chat(Box::new(ServerRoomChat { server: context.server.clone() }));
                        }
                        self.table = Some(table);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Screen for ClientGame {
    fn title(&self) -> String {
        self.game.as_ref().map_or_else(|| "Game".to_string(), |game| game.name.clone())
    }

    fn shows_back(&self) -> bool {
        false
    }

    fn forces_light_theme(&self) -> bool {
        true
    }

    fn quit(&mut self, _frame: &mut Frame) -> bool {
        self.client.borrow_mut().close();
        if let Some(context) = &self.server {
            context.server.borrow_mut().disconnect();
        }
        false
    }

    fn background_update(&mut self, frame: &mut Frame, _dt: f32) {
        if std::mem::take(&mut self.replay_pending) {
            let cached = self.client.borrow().cached_messages();
            // The live inbox holds these too; replay the cached copies once and drop the rest.
            self.client.borrow_mut().take_messages();
            for message in cached {
                self.handle_message(frame, message);
            }
        }
        self.client.borrow_mut().pump(frame);
        let messages = self.client.borrow_mut().take_messages();
        for message in messages {
            self.handle_message(frame, message);
        }
        let (disconnected, reason) = {
            let client = self.client.borrow();
            (client.is_disconnected(), client.disconnect_reason())
        };
        if disconnected && !self.navigated_home {
            frame.sounds.play(SoundEffect::Error);
            let message = match &self.server {
                Some(context) => context.server.borrow().disconnect_message(),
                None => disconnect_message(reason.as_deref()).to_string(),
            };
            self.return_home(frame, &message);
        }
    }

    fn update(&mut self, frame: &mut Frame, dt: f32) {
        if let (Some(context), Some(table)) = (&self.server, &mut self.table) {
            let keys = context.server.borrow_mut().avatar_keys_by_user_id();
            table.set_avatar_keys(keys);
        }
        let mirrored = self.is_mirrored();
        if let Some(table) = &mut self.table {
            table.set_mirrored(mirrored);
            table.update(frame, dt);
            // `ClientGame`'s presence (repeats are ignored).
            let (connected, total) = table.player_counts();
            discord::set_playing(&table.game().name, connected, Some(total), None);
        }
    }

    fn leave(&mut self, _frame: &mut Frame) {
        discord::set_idle();
    }

    fn draw(&mut self, frame: &mut Frame, x: f32, y: f32, width: f32, height: f32) {
        let Some(table) = &mut self.table else {
            let (center_x, center_y) = (x + width / 2.0, y + height / 2.0);
            frame.spinner(center_x, center_y - 30.0, 18.0, None);
            let options = TextOptions::new().width(width).centered();
            let waiting =
                if self.server.is_some() { "Loading the game..." } else { "Waiting for host to start the game..." };
            frame.text(waiting, x, center_y, options);
            if self.roster.len() > 1 {
                let joined = format!("{}/{} players joined", self.roster.len(), self.max_players);
                frame.text(&joined, x, center_y + 28.0, options);
            }
            return;
        };
        if !self.entered {
            self.entered = true;
            table.enter(frame);
        }
        table.draw(frame, x, y, width, height);
        let events = table.take_events();
        for event in events {
            if event == TableEvent::LeaveGame {
                self.return_home(frame, "You left the game.");
            }
        }
    }

    fn key_pressed(&mut self, frame: &mut Frame, key: &'static str, is_repeat: bool) {
        if let Some(table) = &mut self.table {
            table.key_pressed(frame, key, is_repeat);
        }
    }
}

#[cfg(test)]
mod game_reference_tests {
    use super::*;
    use gametable_core::json;
    use gametable_core::models::CardDefinition;

    fn downloaded_game() -> GameDefinition {
        let mut game = GameDefinition::new("g", "G").with_cards(vec![CardDefinition::new("c1", "One")]);
        game.cards_mut().get_mut(0).unwrap().image_path = Some("C:/cache/g/one.png".into());
        game
    }

    #[test]
    fn a_reference_to_the_downloaded_version_gives_the_downloaded_game() {
        let reference = json::decode(r#"{"id":"g","manifestHash":"abc"}"#).unwrap();
        let game = game_from_reference(&reference, Some("abc"), &downloaded_game()).expect("the same version");
        assert_eq!(game.cards()[0].image_path.as_deref(), Some("C:/cache/g/one.png"));
        assert_eq!(game.cards().len(), 1);
    }

    #[test]
    fn another_version_another_game_or_nothing_downloaded_asks_for_the_whole_game() {
        let reference = json::decode(r#"{"id":"g","manifestHash":"abc"}"#).unwrap();
        assert!(game_from_reference(&reference, Some("old"), &downloaded_game()).is_none());
        assert!(game_from_reference(&reference, None, &downloaded_game()).is_none());
        let other = json::decode(r#"{"id":"h","manifestHash":"abc"}"#).unwrap();
        assert!(game_from_reference(&other, Some("abc"), &downloaded_game()).is_none());
        assert!(game_from_reference(&json::decode("{}").unwrap(), Some("abc"), &downloaded_game()).is_none());
    }
}
