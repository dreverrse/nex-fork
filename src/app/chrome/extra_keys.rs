//! The keys a phone keyboard has no room for: Esc, Tab, Ctrl, Alt, the arrows, Home, End,
//! Page Up, Page Down. A row along the bottom of the focused terminal while the on-screen
//! keyboard is up, the way Termux keeps one above its own keyboard.
//!
//! Ctrl and Alt work like the keyboard button's double-tap: tapping arms the modifier, and the
//! next key goes to the program held down (`Ctrl+C`, `Alt+.` and so on). Every other key sends
//! its escape sequence right away.

use egui::{Color32, CornerRadius, Id, Order, Rect, RichText, Stroke, Vec2};

use crate::app::App;
use crate::app::chrome::keyboard_button::{self, Target};
use crate::app::workspace::draw::PANE_RADIUS;
use crate::platform;

/// How tall the row is, and the gap it keeps above the keyboard button.
const ROW_HEIGHT: f32 = 40.0;
const ROW_GAP: f32 = 8.0;
/// Air between the row and the pane's edges, left and right.
const SIDE: f32 = 10.0;

/// What a key on the row does.
#[derive(Clone, Copy)]
enum Key {
    /// Sends these bytes to the program.
    Send(&'static [u8]),
    /// Arms Ctrl for the next key: a terminal has no other way to hold it down.
    Ctrl,
    /// Arms Alt for the next key (`Esc` and the character, as xterm sends it).
    Alt,
}

/// The row, left to right.
const KEYS: [(&str, Key); 12] = [
    ("esc", Key::Send(b"\x1b")),
    ("tab", Key::Send(b"\t")),
    ("ctrl", Key::Ctrl),
    ("alt", Key::Alt),
    ("←", Key::Send(b"\x1b[D")),
    ("↑", Key::Send(b"\x1b[A")),
    ("↓", Key::Send(b"\x1b[B")),
    ("→", Key::Send(b"\x1b[C")),
    ("home", Key::Send(b"\x1b[H")),
    ("end", Key::Send(b"\x1b[F")),
    ("pgup", Key::Send(b"\x1b[5~")),
    ("pgdn", Key::Send(b"\x1b[6~")),
];

impl App {
    /// Draw the row and read the key it tapped, if any. Runs next to the keyboard button, after
    /// the panes are drawn, so it sits over them.
    pub(in crate::app) fn extra_keys(&mut self, ctx: &egui::Context) {
        // A terminal's keys only: an Agents card reads j/k, not escape sequences.
        if self.keyboard_target(ctx) != Some(Target::Terminal) {
            return;
        }
        // With the keyboard down there is nothing to type into; the row goes with it.
        if self.chrome.keyboard_button.down(Target::Terminal) {
            return;
        }

        let button = keyboard_button::button_rect(self.content_area);
        let row = Rect::from_min_max(
            egui::pos2(self.content_area.left() + SIDE, button.top() - ROW_GAP - ROW_HEIGHT),
            egui::pos2(self.content_area.right() - SIDE, button.top() - ROW_GAP),
        );
        if !row.is_positive() {
            return;
        }

        let theme = crate::ui::theme::Theme::from_config(&self.cfg);
        // The strip behind the keys: the terminal's own output shows through otherwise, and the
        // labels stop being readable.
        let painter = ctx.layer_painter(egui::LayerId::new(Order::Middle, Id::new("extra-keys-strip")));
        painter.rect_filled(row, CornerRadius::same(PANE_RADIUS), theme.card.gamma_multiply(0.92));
        painter.rect_stroke(row, CornerRadius::same(PANE_RADIUS), Stroke::new(1.0, theme.text.gamma_multiply(0.14)), egui::StrokeKind::Inside);

        let mut tapped: Option<Key> = None;
        egui::Area::new(Id::new("extra-keys"))
            .order(Order::Foreground)
            .fixed_pos(row.min)
            .show(ctx, |ui| {
                ui.set_clip_rect(row);
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                ui.horizontal_centered(|ui| {
                    let width = (row.width() - 4.0 * KEYS.len() as f32) / KEYS.len() as f32;
                    for (label, key) in KEYS {
                        let text = RichText::new(label).monospace().size(14.0).color(theme.text);
                        let button = egui::Button::new(text)
                            .min_size(Vec2::new(width.max(24.0), ROW_HEIGHT - 8.0))
                            .fill(Color32::TRANSPARENT);
                        if ui.add(button).clicked() {
                            tapped = Some(key);
                        }
                    }
                });
            });

        let Some(key) = tapped else { return };
        match key {
            Key::Send(bytes) => self.send_to_focused(bytes),
            Key::Ctrl => {
                self.chrome.keyboard_button.ctrl_armed = true;
                platform::haptic(platform::Haptic::Release);
            }
            Key::Alt => {
                self.chrome.keyboard_button.alt_armed = true;
                platform::haptic(platform::Haptic::Release);
            }
        }
    }
}
