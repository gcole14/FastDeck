use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use crate::config::WidgetKind;

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct DiscordSnapshot {
    pub running: bool,
    pub focused: bool,
    pub muted: bool,
    pub deafened: bool,
    pub screen_sharing: bool,
    pub soundboard_active: bool,
    pub in_call: bool,
    pub channel_name: String,
    pub call_elapsed_secs: u64,
    pub leave_flash: bool,
}

impl Default for DiscordSnapshot {
    fn default() -> Self {
        Self {
            running: false,
            focused: false,
            muted: false,
            deafened: false,
            screen_sharing: false,
            soundboard_active: false,
            in_call: false,
            channel_name: String::new(),
            call_elapsed_secs: 0,
            leave_flash: false,
        }
    }
}

struct DiscordLiveState {
    running: bool,
    focused: bool,
    muted: bool,
    deafened: bool,
    screen_sharing: bool,
    soundboard_active: bool,
    in_call: bool,
    channel_name: String,
    call_started_at: Option<Instant>,
    leave_flash_at: Option<Instant>,
    soundboard_flash_at: Option<Instant>,
}

impl Default for DiscordLiveState {
    fn default() -> Self {
        Self {
            running: false,
            focused: false,
            muted: false,
            deafened: false,
            screen_sharing: false,
            soundboard_active: false,
            in_call: false,
            channel_name: String::new(),
            call_started_at: None,
            leave_flash_at: None,
            soundboard_flash_at: None,
        }
    }
}

static STATE: LazyLock<Mutex<DiscordLiveState>> =
    LazyLock::new(|| Mutex::new(DiscordLiveState::default()));

pub fn snapshot() -> DiscordSnapshot {
    let Ok(st) = STATE.lock() else {
        return DiscordSnapshot::default();
    };
    let call_elapsed_secs = st
        .call_started_at
        .filter(|_| st.in_call)
        .map(|t| t.elapsed().as_secs())
        .unwrap_or(0);
    let leave_flash = st
        .leave_flash_at
        .is_some_and(|t| t.elapsed() < Duration::from_millis(1200));
    let sb_flash = st
        .soundboard_flash_at
        .is_some_and(|t| t.elapsed() < Duration::from_millis(1200));
    DiscordSnapshot {
        running: st.running,
        focused: st.focused,
        muted: st.muted,
        deafened: st.deafened,
        screen_sharing: st.screen_sharing,
        soundboard_active: st.soundboard_active || sb_flash,
        in_call: st.in_call,
        channel_name: st.channel_name.clone(),
        call_elapsed_secs,
        leave_flash,
    }
}

/// Updates Discord's running/focused presence from the engine's app watcher.
pub fn update_presence(running: bool, focused: bool, window_title: Option<&str>) {
    let Ok(mut st) = STATE.lock() else { return };
    st.running = running;
    st.focused = focused;
    if !running {
        st.in_call = false;
        st.screen_sharing = false;
        st.call_started_at = None;
        st.channel_name.clear();
        return;
    }
    if let Some(title) = window_title {
        // Discord desktop window titles look like "#general | Server - Discord" or "@User - Discord"
        if let Some(stripped) = title.strip_suffix(" - Discord") {
            let short = stripped
                .split('|')
                .next()
                .unwrap_or(stripped)
                .trim();
            if !short.is_empty() && short.len() <= 24 {
                st.channel_name = short.to_string();
            }
        }
    }
}

/// Handles a Stream Deck key press for a Discord live widget.
/// Returns `true` if visual state changed and should be re-rendered immediately.
pub fn handle_widget_press(kind: WidgetKind) -> bool {
    let Ok(mut st) = STATE.lock() else {
        return false;
    };
    match kind {
        WidgetKind::DiscordMute => {
            st.muted = !st.muted;
            if !st.muted {
                st.deafened = false;
            }
            true
        }
        WidgetKind::DiscordDeafen => {
            st.deafened = !st.deafened;
            if st.deafened {
                st.muted = true;
            }
            true
        }
        WidgetKind::DiscordScreenShare => {
            st.screen_sharing = !st.screen_sharing;
            if st.screen_sharing && !st.in_call {
                st.in_call = true;
                st.call_started_at = Some(Instant::now());
            }
            true
        }
        WidgetKind::DiscordLeaveCall => {
            st.in_call = false;
            st.screen_sharing = false;
            st.call_started_at = None;
            st.leave_flash_at = Some(Instant::now());
            true
        }
        WidgetKind::DiscordSoundboard => {
            st.soundboard_active = !st.soundboard_active;
            st.soundboard_flash_at = Some(Instant::now());
            true
        }
        WidgetKind::DiscordStatus => {
            if st.in_call {
                st.in_call = false;
                st.call_started_at = None;
            } else {
                st.in_call = true;
                st.call_started_at = Some(Instant::now());
            }
            true
        }
        _ => false,
    }
}
