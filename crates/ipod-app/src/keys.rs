//! 목록을 키보드로 움직인다.

use eframe::egui::{self, FocusDirection, Key, Rect, Ui};

/// 목록에서 누른 이동 키.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    key: Key,
    times: usize,
    /// Shift를 누르고 있으면 이어서 고른다.
    pub extend: bool,
}

/// 글자를 입력하는 중인지. 단추를 눌러 초점이 남아 있는 것과 구별한다.
pub fn is_typing(ctx: &egui::Context) -> bool {
    ctx.text_edit_focused()
}

/// 이번에 누른 이동 키. 창이나 메뉴가 떠 있으면 부르지 않는다.
pub fn step(ctx: &egui::Context) -> Option<Step> {
    // 한 줄짜리 입력 칸에서는 위아래 키를 쓰지 않으므로 목록을 움직인다.
    let keys = match is_typing(ctx) {
        true => &[Key::ArrowUp, Key::ArrowDown, Key::PageUp, Key::PageDown][..],
        false => &[
            Key::ArrowUp,
            Key::ArrowDown,
            Key::PageUp,
            Key::PageDown,
            Key::Home,
            Key::End,
        ],
    };
    let step = ctx.input(|input| {
        let modifiers = input.modifiers;
        if modifiers.command || modifiers.alt {
            return None;
        }
        let pressed = keys.iter().map(|&key| (key, input.num_presses(key)));
        let (key, times) = pressed.into_iter().find(|(_, times)| *times > 0)?;
        Some(Step {
            key,
            times,
            extend: modifiers.shift,
        })
    })?;
    ctx.memory_mut(|memory| {
        // egui가 같은 키로 단추 사이를 옮겨 다니지 않게 한다.
        memory.move_focus(FocusDirection::None);
        if let Some(focused) = memory.focused() {
            memory.surrender_focus(focused);
        }
    });
    Some(step)
}

impl Step {
    /// `current`에서 움직인 자리. `page`는 한 화면에 보이는 줄 수다. 목록이 비었으면 `None`.
    pub fn target(self, current: Option<usize>, count: usize, page: usize) -> Option<usize> {
        let last = count.checked_sub(1)?;
        let page = page.max(1);
        Some(match (self.key, current) {
            (Key::Home, _) => 0,
            (Key::End, _) => last,
            (Key::ArrowUp, Some(row)) => row.saturating_sub(self.times),
            (Key::ArrowDown, Some(row)) => (row + self.times).min(last),
            (Key::PageUp, Some(row)) => row.saturating_sub(page * self.times),
            (Key::PageDown, Some(row)) => (row + page * self.times).min(last),
            (Key::ArrowUp | Key::PageUp, None) => last,
            _ => 0,
        })
    }
}

/// `ScrollArea::show_rows` 안에서 `row`가 보이게 한다. `first`는 지금 그리는 첫 줄이다.
pub fn scroll_to_row(ui: &Ui, row: usize, first: usize, height: f32) {
    let height = height + ui.spacing().item_spacing.y;
    let top = ui.max_rect().top() + (row as f32 - first as f32) * height;
    let size = egui::vec2(1.0, height);
    let rect = Rect::from_min_size(egui::pos2(ui.max_rect().left(), top), size);
    ui.scroll_to_rect(rect, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_within_the_list() {
        let step = |key, times| Step {
            key,
            times,
            extend: false,
        };
        for (key, times, from, to) in [
            (Key::ArrowDown, 1, Some(3), 4),
            (Key::ArrowDown, 9, Some(3), 9),
            (Key::ArrowUp, 1, Some(0), 0),
            (Key::PageDown, 1, Some(2), 6),
            (Key::PageUp, 1, Some(2), 0),
            (Key::Home, 1, Some(5), 0),
            (Key::End, 1, Some(5), 9),
            (Key::ArrowDown, 1, None, 0),
            (Key::ArrowUp, 1, None, 9),
        ] {
            assert_eq!(step(key, times).target(from, 10, 4), Some(to), "{key:?}");
        }
        assert_eq!(step(Key::ArrowDown, 1).target(None, 0, 4), None);
    }
}
