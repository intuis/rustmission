use std::str::FromStr;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::prelude::*;
use rm_shared::{
    action::{Action, UpdateAction},
    status_task::StatusTask,
};
use transmission_rpc::types::{IdleMode, RatioMode, SessionSetArgs, TorrentSetArgs};

use crate::{
    transmission::{seed_limits::SessionSeedLimits, TorrentAction},
    tui::{
        components::{Component, ComponentAction, InputManager},
        ctx::CTX,
    },
};

use super::TorrentSelection;

/// Sets seeding limits, either of torrents or session-wide.
///
/// Two prompts, ratio then idle minutes. Each takes a number, "unlimited"
/// (or "u"/"off"), for torrents also "global" (or "g"), and leaving it empty
/// keeps the current limit.
pub struct SeedLimits {
    scope: Scope,
    stage: Stage,
    ratio_input_mgr: InputManager,
    idle_input_mgr: InputManager,
    ratio: Limit<f32>,
}

enum Scope {
    Torrents(TorrentSelection),
    Session,
}

enum Stage {
    Ratio,
    Idle,
}

#[derive(Clone, Copy)]
enum Limit<T> {
    Keep,
    Global,
    Unlimited,
    Custom(T),
}

const TORRENT_RATIO_PROMPT: &str = "Ratio limit (global/unlimited/<ratio>): ";
const TORRENT_IDLE_PROMPT: &str = "Idle limit (global/unlimited/<minutes>): ";
const SESSION_RATIO_PROMPT: &str = "Global ratio limit (unlimited/<ratio>): ";
const SESSION_IDLE_PROMPT: &str = "Global idle limit (unlimited/<minutes>): ";

impl SeedLimits {
    /// `current` prefills the prompts with a single torrent's ratio and idle limits.
    pub fn torrents(selection: TorrentSelection, current: Option<(String, String)>) -> Self {
        let (ratio, idle) = current.unwrap_or_default();
        let completions = vec!["global".to_string(), "unlimited".to_string()];

        Self {
            scope: Scope::Torrents(selection),
            stage: Stage::Ratio,
            ratio_input_mgr: InputManager::new_with_value(TORRENT_RATIO_PROMPT.into(), ratio)
                .autocompletions(completions.clone()),
            idle_input_mgr: InputManager::new_with_value(TORRENT_IDLE_PROMPT.into(), idle)
                .autocompletions(completions),
            ratio: Limit::Keep,
        }
    }

    pub fn session() -> Self {
        let (ratio, idle) = SessionSeedLimits::current()
            .map(|limits| {
                (
                    limits
                        .ratio()
                        .map_or("unlimited".to_string(), |r| r.to_string()),
                    limits
                        .idle_minutes()
                        .map_or("unlimited".to_string(), |m| m.to_string()),
                )
            })
            .unwrap_or_default();
        let completions = vec!["unlimited".to_string()];

        Self {
            scope: Scope::Session,
            stage: Stage::Ratio,
            ratio_input_mgr: InputManager::new_with_value(SESSION_RATIO_PROMPT.into(), ratio)
                .autocompletions(completions.clone()),
            idle_input_mgr: InputManager::new_with_value(SESSION_IDLE_PROMPT.into(), idle)
                .autocompletions(completions),
            ratio: Limit::Keep,
        }
    }

    fn allows_global(&self) -> bool {
        matches!(self.scope, Scope::Torrents(_))
    }

    fn handle_input(&mut self, input: KeyEvent) -> ComponentAction {
        if input.code == KeyCode::Esc {
            return ComponentAction::Quit;
        }

        if input.code == KeyCode::Enter {
            return self.confirm_stage();
        }

        let input_mgr = match self.stage {
            Stage::Ratio => &mut self.ratio_input_mgr,
            Stage::Idle => &mut self.idle_input_mgr,
        };

        if input_mgr.handle_key(input).is_some() {
            CTX.send_action(Action::Render);
        }

        ComponentAction::Nothing
    }

    fn confirm_stage(&mut self) -> ComponentAction {
        let allows_global = self.allows_global();

        match self.stage {
            Stage::Ratio => {
                let text = self.ratio_input_mgr.text();
                match parse_limit::<f32>(&text, allows_global) {
                    Some(ratio) if is_valid_ratio(ratio) => {
                        self.ratio = ratio;
                        self.stage = Stage::Idle;
                    }
                    _ => self.mark_invalid(),
                }
                CTX.send_action(Action::Render);
                ComponentAction::Nothing
            }
            Stage::Idle => {
                let text = self.idle_input_mgr.text();
                match parse_limit::<u16>(&text, allows_global) {
                    Some(idle) if is_valid_idle(idle) => {
                        self.apply(self.ratio, idle);
                        ComponentAction::Quit
                    }
                    _ => {
                        self.mark_invalid();
                        CTX.send_action(Action::Render);
                        ComponentAction::Nothing
                    }
                }
            }
        }
    }

    fn mark_invalid(&mut self) {
        let (input_mgr, prompt) = match (&self.stage, &self.scope) {
            (Stage::Ratio, Scope::Torrents(_)) => (&mut self.ratio_input_mgr, TORRENT_RATIO_PROMPT),
            (Stage::Idle, Scope::Torrents(_)) => (&mut self.idle_input_mgr, TORRENT_IDLE_PROMPT),
            (Stage::Ratio, Scope::Session) => (&mut self.ratio_input_mgr, SESSION_RATIO_PROMPT),
            (Stage::Idle, Scope::Session) => (&mut self.idle_input_mgr, SESSION_IDLE_PROMPT),
        };
        input_mgr.set_prompt(format!("Invalid value. {prompt}"));
    }

    fn apply(&self, ratio: Limit<f32>, idle: Limit<u16>) {
        if matches!((ratio, idle), (Limit::Keep, Limit::Keep)) {
            return;
        }

        match &self.scope {
            Scope::Torrents(selection) => {
                let mut args = TorrentSetArgs::default();
                match ratio {
                    Limit::Keep => (),
                    Limit::Global => args.seed_ratio_mode = Some(RatioMode::Global),
                    Limit::Unlimited => args.seed_ratio_mode = Some(RatioMode::Unlimited),
                    Limit::Custom(limit) => {
                        args.seed_ratio_mode = Some(RatioMode::Single);
                        args.seed_ratio_limit = Some(f64::from(limit));
                    }
                }
                match idle {
                    Limit::Keep => (),
                    Limit::Global => args.seed_idle_mode = Some(IdleMode::Global),
                    Limit::Unlimited => args.seed_idle_mode = Some(IdleMode::Unlimited),
                    Limit::Custom(minutes) => {
                        args.seed_idle_mode = Some(IdleMode::Single);
                        args.seed_idle_limit = Some(minutes);
                    }
                }

                let what = match selection {
                    TorrentSelection::Single(_, name) => name.clone(),
                    TorrentSelection::Many(ids) => format!("{} torrents", ids.len()),
                };
                CTX.send_update_action(UpdateAction::StatusTaskSet(StatusTask::new_seed_limits(
                    what,
                )));
                CTX.send_torrent_action(TorrentAction::SetSeedLimits(
                    Box::new(args),
                    selection.ids(),
                ));
            }
            Scope::Session => {
                let mut args = SessionSetArgs::default();
                match ratio {
                    Limit::Keep | Limit::Global => (),
                    Limit::Unlimited => args.seed_ratio_limited = Some(false),
                    Limit::Custom(limit) => {
                        args.seed_ratio_limited = Some(true);
                        args.seed_ratio_limit = Some(limit);
                    }
                }
                match idle {
                    Limit::Keep | Limit::Global => (),
                    Limit::Unlimited => args.idle_seeding_limit_enabled = Some(false),
                    Limit::Custom(minutes) => {
                        args.idle_seeding_limit_enabled = Some(true);
                        args.idle_seeding_limit = Some(i32::from(minutes));
                    }
                }

                CTX.send_update_action(UpdateAction::StatusTaskSet(StatusTask::new_seed_limits(
                    "global defaults",
                )));
                CTX.send_torrent_action(TorrentAction::SetSessionSeedLimits(Box::new(args)));
            }
        }
    }
}

fn parse_limit<T: FromStr>(text: &str, allows_global: bool) -> Option<Limit<T>> {
    match text.trim().to_lowercase().as_str() {
        "" => Some(Limit::Keep),
        "g" | "global" if allows_global => Some(Limit::Global),
        "u" | "unlimited" | "off" | "∞" => Some(Limit::Unlimited),
        number => number.parse().ok().map(Limit::Custom),
    }
}

fn is_valid_ratio(ratio: Limit<f32>) -> bool {
    match ratio {
        Limit::Custom(r) => r.is_finite() && r >= 0.0,
        _ => true,
    }
}

fn is_valid_idle(idle: Limit<u16>) -> bool {
    match idle {
        Limit::Custom(minutes) => minutes >= 1,
        _ => true,
    }
}

impl Component for SeedLimits {
    fn handle_actions(&mut self, action: Action) -> ComponentAction {
        match action {
            Action::Input(input) => self.handle_input(input),
            _ => ComponentAction::Nothing,
        }
    }

    fn render(&mut self, f: &mut Frame, rect: Rect) {
        match self.stage {
            Stage::Ratio => self.ratio_input_mgr.render(f, rect),
            Stage::Idle => self.idle_input_mgr.render(f, rect),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_keywords_and_numbers() {
        assert!(matches!(parse_limit::<f32>("", true), Some(Limit::Keep)));
        assert!(matches!(
            parse_limit::<f32>(" G ", true),
            Some(Limit::Global)
        ));
        assert!(matches!(
            parse_limit::<f32>("unlimited", true),
            Some(Limit::Unlimited)
        ));
        assert!(matches!(
            parse_limit::<f32>("off", false),
            Some(Limit::Unlimited)
        ));
        assert!(matches!(parse_limit::<f32>("1.5", true), Some(Limit::Custom(r)) if r == 1.5));
        assert!(matches!(
            parse_limit::<u16>("30", true),
            Some(Limit::Custom(30))
        ));
    }

    #[test]
    fn rejects_global_for_session_and_garbage() {
        assert!(parse_limit::<f32>("global", false).is_none());
        assert!(parse_limit::<f32>("abc", true).is_none());
        assert!(parse_limit::<u16>("1.5", true).is_none());
        assert!(parse_limit::<u16>("-3", true).is_none());
    }

    #[test]
    fn validates_ranges() {
        assert!(is_valid_ratio(Limit::Custom(0.0)));
        assert!(!is_valid_ratio(Limit::Custom(-1.0)));
        assert!(!is_valid_ratio(Limit::Custom(f32::NAN)));
        assert!(is_valid_idle(Limit::Custom(1)));
        assert!(!is_valid_idle(Limit::Custom(0)));
    }
}
