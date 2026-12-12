//! The keys a phone keyboard has no room for: Esc, Tab, Ctrl, Alt, the arrows, Home, End,
//! Page Up, Page Down. A row along the bottom of the focused terminal while the on-screen
//! keyboard is up, the way Termux keeps one above its own keyboard.
//!
//! Ctrl and Alt work like the keyboard button's double-tap: tapping arms the modifier, and the
//! next key goes to the program held down (`Ctrl+C`, `Alt+.` and so on). Every other key sends
//! its escape sequence right away.
//!
//! The keys are painted and hit-tested by hand rather than laid out by egui: an `Area` measures
//! the whole window, and a `Ui` inside it would centre the keys in that height instead of in the
//! row — the strip would show, and the taps would land on nothing.

use egui::{Align2, CornerRadius, FontId, Id, Order, Pos2, Rect, Stroke, Vec2};

use crate::app::App;
use crate::app::chrome::keyboard_button::{self, Target};
use crate::app::workspace::draw::PANE_RADIUS;
use crate::platform;

/// How tall the row is, and the gap it keeps above the keyboard button.
const ROW_HEIGHT: f32 = 40.0;
const ROW_GAP: f32 = 8.0;
/// Air between the row and the pane's edges, left and right.
const SIDE: f32 = 10.0;
/// Gap between two keys.
const KEY_GAP: f32 = 4.0;

/// What a key on the row does.
#[derive(Debug, Clone, Copy)]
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
        // A terminal's keys only: an Agents card reads j/k, not escape sequences. With the
        // keyboard down there is nothing to type into, so the row goes with it.
        let usable = self.keyboard_target(ctx) == Some(Target::Terminal)
            && !self.chrome.keyboard_button.down(Target::Terminal);
        if !usable {
            self.chrome.extra_keys_rect = None;
            return;
        }
        {
            use std::sync::atomic::{AtomicBool, Ordering};
            static LOGGED: AtomicBool = AtomicBool::new(false);
            if !LOGGED.swap(true, Ordering::Relaxed) {
                platform::debug_log(&format!("row drawn in {:?}", self.content_area));
            }
        }

        let button = keyboard_button::button_rect(self.content_area);
        let row = Rect::from_min_max(
            Pos2::new(self.content_area.left() + SIDE, button.top() - ROW_GAP - ROW_HEIGHT),
            Pos2::new(self.content_area.right() - SIDE, button.top() - ROW_GAP),
        );
        if !row.is_positive() {
            self.chrome.extra_keys_rect = None;
            return;
        }
        // The pane's own mouse handling skips this rect, the way it skips the keyboard button.
        self.chrome.extra_keys_rect = Some(row);

        let theme = crate::ui::theme::Theme::from_config(&self.cfg);
        // The strip behind the keys: the terminal's own output shows through otherwise, and the
        // labels stop being readable.
        let painter = ctx.layer_painter(egui::LayerId::new(Order::Middle, Id::new("extra-keys-strip")));
        painter.rect_filled(row, CornerRadius::same(PANE_RADIUS), theme.card.gamma_multiply(0.92));
        painter.rect_stroke(row, CornerRadius::same(PANE_RADIUS), Stroke::new(1.0, theme.text.gamma_multiply(0.14)), egui::StrokeKind::Inside);

        // The keys share the row evenly, whatever the width of the window.
        let count = KEYS.len() as f32;
        let key_width = ((row.width() - 2.0 * KEY_GAP - KEY_GAP * (count - 1.0)) / count).max(16.0);
        let key_height = ROW_HEIGHT - 8.0;
        let left = row.left() + KEY_GAP + ((row.width() - 2.0 * KEY_GAP - (key_width * count + KEY_GAP * (count - 1.0))) / 2.0).max(0.0);

        // A tap anywhere on the row is the row's: the terminal underneath never sees it.
        let pointer = ctx.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::PointerButton { pos, pressed: true, button: egui::PointerButton::Primary, .. } => Some(*pos),
                _ => None,
            })
        });

        let ctrl_armed = self.chrome.keyboard_button.ctrl_armed;
        let alt_armed = self.chrome.keyboard_button.alt_armed;
        let mut tapped: Option<Key> = None;

        for (index, (label, key)) in KEYS.iter().enumerate() {
            let x = left + index as f32 * (key_width + KEY_GAP);
            let cell = Rect::from_min_size(Pos2::new(x, row.top() + 4.0), Vec2::new(key_width, key_height));
            // An armed modifier stays lit, so the next tap isn't a surprise.
            let armed = match key {
                Key::Ctrl => ctrl_armed,
                Key::Alt => alt_armed,
                Key::Send(_) => false,
            };
            if armed {
                painter.rect_filled(cell, CornerRadius::same(6), theme.text.gamma_multiply(0.16));
            }
            let colour = if armed { theme.text_bright } else { theme.text.gamma_multiply(0.85) };
            let size = if key_width < 30.0 { 10.0 } else { 12.0 };
            painter.text(cell.center(), Align2::CENTER_CENTER, label, FontId::monospace(size), colour);
            if pointer.is_some_and(|p| cell.contains(p)) {
                tapped = Some(*key);
            }
        }

        let Some(key) = tapped else { return };
        platform::debug_log(&format!("row tap {key:?} at {pointer:?}"));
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
