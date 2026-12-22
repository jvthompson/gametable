//! The docked panel on the right edge of the table: Chat, Log and Library as tabs of one panel. A
//! handle in the middle of the panel's left edge (on the screen's edge while the panel is hidden)
//! shows or hides it, and the table squeezes to the left of the panel instead of being covered.

use crate::app::Frame;
use crate::graphics::draw_list::Color;
use crate::table::screen::TableScreen;
use crate::ui::context::RegionOptions;
use crate::ui::draw::TextOptions;
use crate::ui::theme::{Weight, fixed};

/// The panel's width when fully open.
pub const DOCK_WIDTH: f32 = 400.0;
const TAB_BAR_HEIGHT: f32 = 48.0;
const TAB_SIDE_PADDING: f32 = 16.0;
const HANDLE_WIDTH: f32 = 22.0;
const HANDLE_HEIGHT: f32 = 72.0;
const UNREAD_DOT_RADIUS: f32 = 4.0;

/// The dock's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DockTab {
    #[default]
    Chat,
    Log,
    Library,
}

impl DockTab {
    pub fn label(self) -> &'static str {
        match self {
            DockTab::Chat => "Chat",
            DockTab::Log => "Log",
            DockTab::Library => "Library",
        }
    }

    fn region_id(self) -> &'static str {
        match self {
            DockTab::Chat => "dock:tab:chat",
            DockTab::Log => "dock:tab:log",
            DockTab::Library => "dock:tab:library",
        }
    }
}

impl TableScreen {
    /// The tabs this game offers: chat only where there is a chat (server games and practice).
    pub(super) fn dock_tabs(&self) -> Vec<DockTab> {
        let mut tabs = Vec::new();
        if self.is_chat_available() {
            tabs.push(DockTab::Chat);
        }
        tabs.push(DockTab::Log);
        tabs.push(DockTab::Library);
        tabs
    }

    /// Shows the dock on `tab`.
    pub(super) fn open_dock(&mut self, tab: DockTab) {
        let tab = if self.dock_tabs().contains(&tab) { tab } else { DockTab::Log };
        self.dock_tab = tab;
        self.dock_open = true;
        if tab == DockTab::Log {
            self.release_held_keys();
            self.log_scroll_to_end = true;
        }
    }

    /// The C and L keys: open the dock on that tab, or hide it when it is already showing it.
    pub(super) fn toggle_dock_tab(&mut self, tab: DockTab) {
        if self.dock_open && self.dock_tab == tab {
            self.dock_open = false;
        } else {
            self.open_dock(tab);
        }
    }

    /// Whether the dock is showing (or sliding in).
    pub fn is_dock_open(&self) -> bool {
        self.dock_open
    }

    /// The width of the table's area on screen, which the open dock narrows.
    pub fn table_width(&self) -> f32 {
        self.table_rect().width
    }

    /// The label of the tab the dock is on.
    pub fn dock_tab_label(&self) -> &'static str {
        self.dock_tab.label()
    }

    /// How much of the screen's width the dock takes right now (it slides in and out).
    pub(super) fn dock_squeeze(&self) -> f32 {
        DOCK_WIDTH * self.dock_animation
    }

    /// Chat lines that arrived while the Chat tab was not showing.
    fn has_unread_chat(&self) -> bool {
        let line_count = match &self.room_chat {
            Some(chat) => chat.lines().len(),
            None => self.local_chat.len(),
        };
        line_count > self.seen_chat && !(self.dock_open && self.dock_tab == DockTab::Chat)
    }

    /// The panel with its tabs and the handle. Drawn as an overlay above the table.
    pub(super) fn draw_dock(&mut self, frame: &mut Frame) {
        let (screen_width, screen_height) = frame.ui.screen_size();
        let top = frame.ui.content_top;
        let height = screen_height - top;
        let squeeze = self.dock_squeeze();
        let x = screen_width - squeeze;
        let unread = self.has_unread_chat();
        self.draw_dock_handle(frame, x, top, height, unread);
        if self.dock_animation <= 0.001 {
            return;
        }
        frame.ui.cover(x, top, DOCK_WIDTH, height);
        frame.fill_rect(x, top, DOCK_WIDTH, height, 0.0, fixed::OVERLAY_PANEL);
        self.draw_dock_tabs(frame, x, top, unread);
        let (content_y, content_height) = (top + TAB_BAR_HEIGHT, height - TAB_BAR_HEIGHT);
        match self.dock_tab {
            DockTab::Chat if self.is_chat_available() => {
                self.draw_chat(frame, x, content_y, DOCK_WIDTH, content_height)
            }
            DockTab::Library => self.draw_library(frame, x, content_y, DOCK_WIDTH, content_height),
            _ => self.draw_log(frame, x, content_y, DOCK_WIDTH, content_height),
        }
    }

    /// The tab row: each label with a bar under the chosen one, and a dot on Chat when there is
    /// something new to read.
    fn draw_dock_tabs(&mut self, frame: &mut Frame, x: f32, y: f32, unread: bool) {
        let white = Color::rgba(1.0, 1.0, 1.0, 1.0);
        let faded = Color::rgba(1.0, 1.0, 1.0, 0.6);
        let mut tab_x = x;
        for tab in self.dock_tabs() {
            let label_width = frame.text_width(tab.label(), 14.0, Weight::Medium);
            let tab_width = label_width + 2.0 * TAB_SIDE_PADDING;
            let region = frame.ui.region(tab.region_id(), tab_x, y, tab_width, TAB_BAR_HEIGHT, RegionOptions::hand());
            let chosen = self.dock_tab == tab;
            if region.hovered && !chosen {
                frame.fill_rect(tab_x, y, tab_width, TAB_BAR_HEIGHT, 0.0, Color::rgba(1.0, 1.0, 1.0, 0.08));
            }
            let options =
                TextOptions::new().medium().middle_of(TAB_BAR_HEIGHT).color(if chosen { white } else { faded });
            frame.text(tab.label(), tab_x + TAB_SIDE_PADDING, y, options);
            if chosen {
                frame.fill_rect(tab_x + 8.0, y + TAB_BAR_HEIGHT - 3.0, tab_width - 16.0, 3.0, 1.5, white);
            }
            if tab == DockTab::Chat && unread {
                let dot_x = tab_x + TAB_SIDE_PADDING + label_width + 8.0;
                frame.circle(
                    crate::graphics::tessellation::DrawMode::Fill,
                    dot_x,
                    y + TAB_BAR_HEIGHT / 2.0 - 6.0,
                    UNREAD_DOT_RADIUS,
                    fixed::RED_ACCENT,
                );
            }
            if region.clicked {
                self.dock_tab = tab;
                if tab == DockTab::Log {
                    self.log_scroll_to_end = true;
                }
            }
            tab_x += tab_width;
        }
        frame.fill_rect(x, y + TAB_BAR_HEIGHT - 1.0, DOCK_WIDTH, 1.0, 0.0, Color::rgba(1.0, 1.0, 1.0, 0.12));
    }

    /// The tab on the panel's left edge, halfway up. It rides the edge as the panel slides, so with
    /// the panel hidden it sits against the screen's edge.
    fn draw_dock_handle(&mut self, frame: &mut Frame, panel_x: f32, top: f32, height: f32, unread: bool) {
        let handle_x = panel_x - HANDLE_WIDTH;
        let handle_y = top + (height - HANDLE_HEIGHT) / 2.0;
        frame.ui.cover(handle_x, handle_y, HANDLE_WIDTH, HANDLE_HEIGHT);
        let tooltip = if self.dock_open { "Hide the panel" } else { "Show chat, log and card library" };
        let region = frame.ui.region(
            "dock:handle",
            handle_x,
            handle_y,
            HANDLE_WIDTH,
            HANDLE_HEIGHT,
            RegionOptions::hand().with_tooltip(Some(tooltip)),
        );
        let fill = if region.hovered { Color::rgba(0.2, 0.2, 0.22, 0.96) } else { fixed::OVERLAY_PANEL };
        frame.fill_rect(handle_x, handle_y, HANDLE_WIDTH + 4.0, HANDLE_HEIGHT, 8.0, fill);
        let icon = if self.dock_open { "chevron_right" } else { "chevron_left" };
        frame.icon(
            icon,
            handle_x + 1.0,
            handle_y + (HANDLE_HEIGHT - 20.0) / 2.0,
            20.0,
            Color::rgba(1.0, 1.0, 1.0, 0.9),
        );
        if unread && !self.dock_open {
            frame.circle(
                crate::graphics::tessellation::DrawMode::Fill,
                handle_x + 6.0,
                handle_y + 10.0,
                UNREAD_DOT_RADIUS,
                fixed::RED_ACCENT,
            );
        }
        if region.clicked {
            if self.dock_open {
                self.dock_open = false;
            } else {
                // Back to the tab that was showing.
                let tab = self.dock_tab;
                self.open_dock(tab);
            }
        }
    }
}
