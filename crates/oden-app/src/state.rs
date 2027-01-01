#![allow(dead_code)]

use gpui::{App, Global, Pixels, px};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub enum AppMode {
    Search,
    List,
    Graph,
    Settings,
    IssueLogs,
}

pub struct SelectedIdState {
    pub selected_id: Option<Uuid>,
}

impl SelectedIdState {
    pub fn init() -> Self {
        Self { selected_id: None }
    }
}

#[derive(Clone, Copy, Default)]
pub struct FocusModeState {
    pub active: bool,
    pub transitions: usize,
}

impl FocusModeState {
    pub fn toggle(&mut self) {
        self.active = !self.active;
        self.transitions += 1;
    }
}

pub struct FontSizeState {
    size: f32,
}

impl Global for FontSizeState {}

impl FontSizeState {
    pub const DEFAULT: f32 = 14.;
    pub const MIN: f32 = 8.;
    pub const MAX: f32 = 40.;
    pub const STEP: f32 = 1.;

    pub fn init(cx: &mut App) {
        cx.set_global(Self::default());
    }

    pub fn get(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    pub fn size(&self) -> Pixels {
        px(self.size)
    }

    pub fn scale(&self) -> f32 {
        self.size / Self::DEFAULT
    }

    pub fn increase(&mut self) {
        self.size = (self.size + Self::STEP).min(Self::MAX);
    }

    pub fn decrease(&mut self) {
        self.size = (self.size - Self::STEP).max(Self::MIN);
    }

    pub fn reset(&mut self) {
        self.size = Self::DEFAULT;
    }
}

impl Default for FontSizeState {
    fn default() -> Self {
        Self {
            size: Self::DEFAULT,
        }
    }
}

impl std::fmt::Display for AppMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            AppMode::Search => "Search",
            AppMode::List => "List",
            AppMode::Graph => "Graph",
            AppMode::Settings => "Settings",
            AppMode::IssueLogs => "Issue Logs",
        };
        write!(f, "{}", s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_at_default() {
        assert_eq!(FontSizeState::default().size(), px(FontSizeState::DEFAULT));
    }

    #[test]
    fn increase_and_decrease_step() {
        let mut state = FontSizeState::default();
        state.increase();
        assert_eq!(
            state.size(),
            px(FontSizeState::DEFAULT + FontSizeState::STEP)
        );
        state.decrease();
        state.decrease();
        assert_eq!(
            state.size(),
            px(FontSizeState::DEFAULT - FontSizeState::STEP)
        );
    }

    #[test]
    fn clamps_to_bounds() {
        let mut state = FontSizeState::default();
        for _ in 0..100 {
            state.increase();
        }
        assert_eq!(state.size(), px(FontSizeState::MAX));
        for _ in 0..100 {
            state.decrease();
        }
        assert_eq!(state.size(), px(FontSizeState::MIN));
    }

    #[test]
    fn reset_restores_default() {
        let mut state = FontSizeState::default();
        state.increase();
        state.reset();
        assert_eq!(state.size(), px(FontSizeState::DEFAULT));
    }
}
