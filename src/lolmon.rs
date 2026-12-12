use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use image::RgbaImage;
use serde_json::Value;
use windows_sys::Win32::Networking::WinHttp::{
    SECURITY_FLAG_IGNORE_CERT_CN_INVALID, SECURITY_FLAG_IGNORE_CERT_DATE_INVALID,
    SECURITY_FLAG_IGNORE_CERT_WRONG_USAGE, SECURITY_FLAG_IGNORE_UNKNOWN_CA,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_SECURITY_FLAGS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
};

#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct LolPlayerState {
    pub champion: String,
    pub ddragon_id: String,
    pub short_name: String,
    pub role: String,
    pub level: u32,
    pub is_dead: bool,
    pub respawn_secs: f32,
    pub is_enemy: bool,
    pub is_me: bool,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub cs: u32,
    pub ward_score: f32,
    pub item_gold: u32,
    /// `None` if ult not yet unlocked (level < 6), `Some(0.0)` if ready, `Some(>0.0)` if on tracked cooldown.
    pub ult_remaining_secs: Option<f32>,
    pub ult_max_secs: f32,
}

#[derive(Debug, Clone, Default)]
pub struct InhibState {
    pub down: bool,
    pub respawn_secs: f32,
    pub respawning_soon: bool,
    pub lane_turrets_left: u8,
}

#[derive(Debug, Clone, Default)]
pub struct TeamStructures {
    pub nexus_turrets_alive: u8,
    pub nexus_exposed: bool,
    pub total_turrets_alive: u8,
    pub inhib_top: InhibState,
    pub inhib_mid: InhibState,
    pub inhib_bot: InhibState,
}

#[derive(Debug, Clone, Default)]
pub struct ObjectiveTimer {
    pub name: String,
    pub element: String,
    pub alive: bool,
    pub countdown_secs: f32,
    pub ally_count: u8,
    pub enemy_count: u8,
    pub ally_elements: Vec<String>,
    pub enemy_elements: Vec<String>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct LolSnapshot {
    pub connected: bool,
    pub demo_mode: bool,
    pub game_time_secs: f64,
    pub map_number: u32,
    pub game_mode: String,
    pub my_team: String,
    pub my_champion: String,
    pub my_level: u32,
    pub current_gold: f32,
    pub my_cs: u32,
    pub cs_per_min: f32,
    pub my_kills: u32,
    pub my_deaths: u32,
    pub my_assists: u32,
    pub my_ward_score: f32,
    pub my_hp_pct: f32,
    pub ally_kills: u32,
    pub enemy_kills: u32,
    pub ally_item_gold: u32,
    pub enemy_item_gold: u32,
    pub dragon: ObjectiveTimer,
    pub baron: ObjectiveTimer,
    pub ally_structures: TeamStructures,
    pub enemy_structures: TeamStructures,
    pub allies: Vec<LolPlayerState>,
    pub enemies: Vec<LolPlayerState>,
}

impl Default for LolSnapshot {
    fn default() -> Self {
        Self {
            connected: false,
            demo_mode: false,
            game_time_secs: 0.0,
            map_number: 11,
            game_mode: String::new(),
            my_team: "ORDER".into(),
            my_champion: String::new(),
            my_level: 1,
            current_gold: 0.0,
            my_cs: 0,
            cs_per_min: 0.0,
            my_kills: 0,
            my_deaths: 0,
            my_assists: 0,
            my_ward_score: 0.0,
            my_hp_pct: 100.0,
            ally_kills: 0,
            enemy_kills: 0,
            ally_item_gold: 0,
            enemy_item_gold: 0,
            dragon: ObjectiveTimer {
                name: "DRAGON".into(),
                countdown_secs: 300.0,
                ..Default::default()
            },
            baron: ObjectiveTimer {
                name: "BARON".into(),
                countdown_secs: 1200.0,
                ..Default::default()
            },
            ally_structures: TeamStructures {
                nexus_turrets_alive: 2,
                total_turrets_alive: 11,
                inhib_top: InhibState {
                    lane_turrets_left: 3,
                    ..Default::default()
                },
                inhib_mid: InhibState {
                    lane_turrets_left: 3,
                    ..Default::default()
                },
                inhib_bot: InhibState {
                    lane_turrets_left: 3,
                    ..Default::default()
                },
                ..Default::default()
            },
            enemy_structures: TeamStructures {
                nexus_turrets_alive: 2,
                total_turrets_alive: 11,
                inhib_top: InhibState {
                    lane_turrets_left: 3,
                    ..Default::default()
                },
                inhib_mid: InhibState {
                    lane_turrets_left: 3,
                    ..Default::default()
                },
                inhib_bot: InhibState {
                    lane_turrets_left: 3,
                    ..Default::default()
                },
                ..Default::default()
            },
            allies: Vec::new(),
            enemies: Vec::new(),
        }
    }
}

struct UltTrack {
    started_at: Instant,
    duration_secs: f32,
}

struct LiveSample {
    snap: LolSnapshot,
    fetched_at: Instant,
}

struct LolRuntime {
    live: Option<LiveSample>,
    demo_started: Option<Instant>,
    ult_timers: HashMap<(bool, usize), UltTrack>,
    last_needed: Instant,
}

impl Default for LolRuntime {
    fn default() -> Self {
        Self {
            live: None,
            demo_started: None,
            ult_timers: HashMap::new(),
            last_needed: Instant::now() - Duration::from_secs(60),
        }
    }
}

static RUNTIME: LazyLock<Mutex<LolRuntime>> =
    LazyLock::new(|| Mutex::new(LolRuntime::default()));
static DEMO_MODE: AtomicBool = AtomicBool::new(false);
static WORKER_STARTED: AtomicBool = AtomicBool::new(false);

pub fn ensure_started() {
    if WORKER_STARTED
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::Relaxed)
        .is_ok()
    {
        thread::spawn(poll_loop);
    }
}

pub fn mark_needed() {
    ensure_started();
    if let Ok(mut rt) = RUNTIME.lock() {
        rt.last_needed = Instant::now();
    }
}

pub fn is_demo_mode() -> bool {
    DEMO_MODE.load(Ordering::Relaxed)
}

pub fn is_live_connected() -> bool {
    RUNTIME
        .lock()
        .map(|rt| rt.live.is_some())
        .unwrap_or(false)
}

pub fn set_demo_mode(enabled: bool) {
    DEMO_MODE.store(enabled, Ordering::SeqCst);
    if let Ok(mut rt) = RUNTIME.lock() {
        if enabled {
            rt.demo_started = Some(Instant::now());
            rt.ult_timers.clear();
            rt.ult_timers.insert(
                (true, 0),
                UltTrack {
                    started_at: Instant::now() - Duration::from_secs(48),
                    duration_secs: 90.0,
                },
            );
            rt.ult_timers.insert(
                (true, 2),
                UltTrack {
                    started_at: Instant::now() - Duration::from_secs(61),
                    duration_secs: 80.0,
                },
            );
            rt.ult_timers.insert(
                (true, 3),
                UltTrack {
                    started_at: Instant::now() - Duration::from_secs(12),
                    duration_secs: 70.0,
                },
            );
            rt.ult_timers.insert(
                (false, 1),
                UltTrack {
                    started_at: Instant::now() - Duration::from_secs(36),
                    duration_secs: 100.0,
                },
            );
            rt.ult_timers.insert(
                (false, 2),
                UltTrack {
                    started_at: Instant::now() - Duration::from_secs(36),
                    duration_secs: 50.0,
                },
            );
        } else {
            rt.demo_started = None;
            rt.ult_timers.clear();
        }
    }
}

pub fn toggle_demo_mode() -> bool {
    let next = !is_demo_mode();
    set_demo_mode(next);
    next
}

/// Toggles an interactive ultimate cooldown timer when the user taps a champion slot on the deck.
pub fn toggle_ult_timer(is_enemy: bool, slot: usize) {
    let snap = snapshot();
    let player = if is_enemy {
        snap.enemies.get(slot)
    } else {
        snap.allies.get(slot)
    };
    let (champ, level) = player
        .map(|p| (p.champion.as_str(), p.level))
        .unwrap_or(("", 11));
    if level < 6 {
        return;
    }
    let cd = estimate_ult_cooldown_secs(champ, level);
    if let Ok(mut rt) = RUNTIME.lock() {
        let key = (is_enemy, slot);
        let currently_cooling = rt
            .ult_timers
            .get(&key)
            .is_some_and(|t| t.started_at.elapsed().as_secs_f32() < t.duration_secs);
        if currently_cooling {
            rt.ult_timers.remove(&key);
        } else {
            rt.ult_timers.insert(
                key,
                UltTrack {
                    started_at: Instant::now(),
                    duration_secs: cd,
                },
            );
        }
    }
}

pub fn snapshot() -> LolSnapshot {
    mark_needed();
    let Ok(rt) = RUNTIME.lock() else {
        return LolSnapshot::default();
    };

    let mut snap = if let Some(ref sample) = rt.live {
        let dt = sample.fetched_at.elapsed().as_secs_f64().min(5.0);
        advance_snapshot(&sample.snap, dt)
    } else if DEMO_MODE.load(Ordering::Relaxed) {
        let elapsed = rt
            .demo_started
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        build_demo_snapshot(elapsed)
    } else {
        LolSnapshot::default()
    };

    // Apply interactive / tracked ultimate cooldowns
    apply_ult_tracks(&mut snap.allies, false, &rt.ult_timers);
    apply_ult_tracks(&mut snap.enemies, true, &rt.ult_timers);
    snap
}

/// Smoothly advances clock and countdown timers between 1-second Riot Live Client API polls
/// (matching 2ndScreen's `gameNow()` interpolation).
fn advance_snapshot(base: &LolSnapshot, dt_f64: f64) -> LolSnapshot {
    let mut s = base.clone();
    if dt_f64 <= 0.01 {
        return s;
    }
    let dt = dt_f64 as f32;
    s.game_time_secs += dt_f64;

    if !s.dragon.alive {
        s.dragon.countdown_secs = (s.dragon.countdown_secs - dt).max(0.0);
        if s.dragon.countdown_secs <= 0.5 {
            s.dragon.alive = true;
            s.dragon.countdown_secs = 0.0;
        }
    }
    if !s.baron.alive {
        s.baron.countdown_secs = (s.baron.countdown_secs - dt).max(0.0);
        if s.baron.countdown_secs <= 0.5 {
            s.baron.alive = true;
            s.baron.countdown_secs = 0.0;
        }
    }
    for team in [&mut s.ally_structures, &mut s.enemy_structures] {
        for inh in [&mut team.inhib_top, &mut team.inhib_mid, &mut team.inhib_bot] {
            if inh.down {
                inh.respawn_secs = (inh.respawn_secs - dt).max(0.0);
                if inh.respawn_secs <= 0.5 {
                    inh.down = false;
                    inh.respawn_secs = 0.0;
                    inh.respawning_soon = false;
                }
            }
        }
    }
    for p in s.allies.iter_mut().chain(s.enemies.iter_mut()) {
        if p.is_dead && p.respawn_secs > 0.0 {
            p.respawn_secs = (p.respawn_secs - dt).max(0.0);
            if p.respawn_secs <= 0.2 {
                p.is_dead = false;
            }
        }
    }
    s
}

fn apply_ult_tracks(
    players: &mut [LolPlayerState],
    is_enemy: bool,
    tracks: &HashMap<(bool, usize), UltTrack>,
) {
    for (idx, p) in players.iter_mut().enumerate() {
        let max_cd = estimate_ult_cooldown_secs(&p.champion, p.level);
        p.ult_max_secs = max_cd;
        if p.level < 6 {
            p.ult_remaining_secs = None;
            continue;
        }
        if let Some(tr) = tracks.get(&(is_enemy, idx)) {
            let rem = (tr.duration_secs - tr.started_at.elapsed().as_secs_f32()).max(0.0);
            p.ult_remaining_secs = Some(rem);
        } else {
            p.ult_remaining_secs = Some(0.0);
        }
    }
}

fn poll_loop() {
    loop {
        let needed = RUNTIME
            .lock()
            .map(|rt| rt.last_needed.elapsed() < Duration::from_secs(12))
            .unwrap_or(false);

        if needed {
            match fetch_live_client_allgamedata() {
                Some(parsed) => {
                    if let Ok(mut rt) = RUNTIME.lock() {
                        rt.live = Some(LiveSample {
                            snap: parsed,
                            fetched_at: Instant::now(),
                        });
                    }
                    thread::sleep(Duration::from_millis(900));
                    continue;
                }
                None => {
                    if let Ok(mut rt) = RUNTIME.lock() {
                        if rt.live.is_some() {
                            rt.live = None;
                            rt.ult_timers.clear();
                        }
                    }
                    thread::sleep(Duration::from_millis(1500));
                    continue;
                }
            }
        }
        thread::sleep(Duration::from_millis(1000));
    }
}

fn fetch_live_client_allgamedata() -> Option<LolSnapshot> {
    if let Ok(mock_path) = std::env::var("FASTDECK_LEAGUE_MOCK") {
        if let Ok(text) = fs::read_to_string(&mock_path) {
            if let Ok(json) = serde_json::from_str::<Value>(&text) {
                return parse_allgamedata(&json);
            }
        }
    }
    let body = winhttp_get_localhost_https(2999, "/liveclientdata/allgamedata")?;
    let json: Value = serde_json::from_slice(&body).ok()?;
    parse_allgamedata(&json)
}

/// Parses Riot's official `/liveclientdata/allgamedata` JSON payload into a clean `LolSnapshot`.
pub fn parse_allgamedata(root: &Value) -> Option<LolSnapshot> {
    let game_data = root.get("gameData")?;
    let game_time = game_data
        .get("gameTime")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let game_mode = game_data
        .get("gameMode")
        .and_then(|v| v.as_str())
        .unwrap_or("CLASSIC")
        .to_string();
    let map_number = game_data
        .get("mapNumber")
        .and_then(|v| v.as_u64())
        .unwrap_or(11) as u32;

    let active = root.get("activePlayer");
    let current_gold = active
        .and_then(|a| a.get("currentGold"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0) as f32;
    let my_level = active
        .and_then(|a| a.get("level"))
        .and_then(|v| v.as_u64())
        .unwrap_or(1) as u32;
    let active_name = active
        .and_then(|a| {
            a.get("riotId")
                .or_else(|| a.get("summonerName"))
                .or_else(|| a.get("riotIdGameName"))
        })
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let active_game_name = active
        .and_then(|a| a.get("riotIdGameName"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let my_hp_pct = active
        .and_then(|a| a.get("championStats"))
        .map(|st| {
            let cur = st.get("currentHealth").and_then(|v| v.as_f64()).unwrap_or(1.0);
            let max = st.get("maxHealth").and_then(|v| v.as_f64()).unwrap_or(1.0).max(1.0);
            ((cur / max) * 100.0).clamp(0.0, 100.0) as f32
        })
        .unwrap_or(100.0);

    let players_json = root
        .get("allPlayers")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    // Determine active player's team ("ORDER" = Blue, "CHAOS" = Red)
    let mut my_team = "ORDER".to_string();
    let mut my_champion = String::new();
    let mut my_cs = 0u32;
    let mut my_kills = 0u32;
    let mut my_deaths = 0u32;
    let mut my_assists = 0u32;
    let mut my_ward_score = 0.0f32;
    let mut name_to_team: HashMap<String, String> = HashMap::new();

    for p in &players_json {
        let team = p
            .get("team")
            .and_then(|v| v.as_str())
            .unwrap_or("ORDER")
            .to_string();
        for key in ["riotId", "summonerName", "riotIdGameName"] {
            if let Some(n) = p.get(key).and_then(|v| v.as_str()) {
                if !n.is_empty() {
                    let lower = n.to_ascii_lowercase();
                    if let Some((prefix, _)) = lower.split_once('#') {
                        if !prefix.is_empty() {
                            name_to_team.insert(prefix.to_string(), team.clone());
                        }
                    }
                    name_to_team.insert(lower, team.clone());
                }
            }
        }
        let is_me = is_same_player(p, active_name, active_game_name);
        if is_me {
            my_team = team;
            my_champion = p
                .get("championName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if let Some(sc) = p.get("scores") {
                my_cs = sc.get("creepScore").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                my_kills = sc.get("kills").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                my_deaths = sc.get("deaths").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                my_assists = sc.get("assists").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                my_ward_score = sc
                    .get("wardScore")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as f32;
            }
        }
    }

    let mut allies = Vec::new();
    let mut enemies = Vec::new();
    for p in &players_json {
        let team = p.get("team").and_then(|v| v.as_str()).unwrap_or("ORDER");
        let is_enemy = !team.eq_ignore_ascii_case(&my_team);
        let champion = p
            .get("championName")
            .and_then(|v| v.as_str())
            .unwrap_or("Champ")
            .to_string();
        let raw_champ = p
            .get("rawChampionName")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let ddragon_id = resolve_ddragon_id(&champion, raw_champ);
        let pos = p.get("position").and_then(|v| v.as_str()).unwrap_or("");
        let level = p.get("level").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
        let is_dead = p.get("isDead").and_then(|v| v.as_bool()).unwrap_or(false);
        let respawn_secs = p
            .get("respawnTimer")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
            .max(0.0) as f32;
        let sc = p.get("scores");
        let kills = sc.and_then(|s| s.get("kills")).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let deaths = sc.and_then(|s| s.get("deaths")).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let assists = sc.and_then(|s| s.get("assists")).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let cs = sc.and_then(|s| s.get("creepScore")).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let ward_score = sc
            .and_then(|s| s.get("wardScore"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        let item_gold = p
            .get("items")
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .map(|it| {
                        let price = it.get("price").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let count = it.get("count").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as u32;
                        price.saturating_mul(count)
                    })
                    .sum()
            })
            .unwrap_or(0);

        let state = LolPlayerState {
            short_name: shorten_champion(&champion),
            champion,
            ddragon_id,
            role: normalize_role(pos).into(),
            level,
            is_dead,
            respawn_secs,
            is_enemy,
            is_me: is_same_player(p, active_name, active_game_name),
            kills,
            deaths,
            assists,
            cs,
            ward_score,
            item_gold,
            ult_remaining_secs: if level >= 6 { Some(0.0) } else { None },
            ult_max_secs: 90.0,
        };
        if is_enemy {
            enemies.push(state);
        } else {
            allies.push(state);
        }
    }

    sort_team_by_role(&mut allies);
    sort_team_by_role(&mut enemies);

    let ally_kills: u32 = allies.iter().map(|p| p.kills).sum();
    let enemy_kills: u32 = enemies.iter().map(|p| p.kills).sum();
    let ally_item_gold: u32 = allies.iter().map(|p| p.item_gold).sum();
    let enemy_item_gold: u32 = enemies.iter().map(|p| p.item_gold).sum();

    let events = root
        .get("events")
        .and_then(|e| e.get("Events"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let (dragon, baron, ally_structures, enemy_structures) =
        compute_objectives_and_structures(game_time, &my_team, &name_to_team, &events);

    let cs_per_min = if game_time >= 30.0 {
        (my_cs as f64 / (game_time / 60.0)) as f32
    } else {
        0.0
    };

    Some(LolSnapshot {
        connected: true,
        demo_mode: false,
        game_time_secs: game_time,
        map_number,
        game_mode,
        my_team,
        my_champion,
        my_level,
        current_gold,
        my_cs,
        cs_per_min,
        my_kills,
        my_deaths,
        my_assists,
        my_ward_score,
        my_hp_pct,
        ally_kills,
        enemy_kills,
        ally_item_gold,
        enemy_item_gold,
        dragon,
        baron,
        ally_structures,
        enemy_structures,
        allies,
        enemies,
    })
}

fn compute_objectives_and_structures(
    game_time: f64,
    my_team: &str,
    name_to_team: &HashMap<String, String>,
    events: &[Value],
) -> (ObjectiveTimer, ObjectiveTimer, TeamStructures, TeamStructures) {
    let mut ally_dragons: u8 = 0;
    let mut enemy_dragons: u8 = 0;
    let mut ally_dragon_elems: Vec<String> = Vec::new();
    let mut enemy_dragon_elems: Vec<String> = Vec::new();
    let mut last_dragon_kill: Option<f64> = None;
    let mut last_dragon_type = String::new();
    let mut elder_active = false;

    let mut last_baron_kill: Option<f64> = None;
    let mut herald_killed = false;
    let mut grub_kills: u8 = 0;
    let mut ally_barons: u8 = 0;
    let mut enemy_barons: u8 = 0;

    let mut t1 = TeamStructures {
        nexus_turrets_alive: 2,
        nexus_exposed: false,
        total_turrets_alive: 11,
        inhib_top: InhibState {
            lane_turrets_left: 3,
            ..Default::default()
        },
        inhib_mid: InhibState {
            lane_turrets_left: 3,
            ..Default::default()
        },
        inhib_bot: InhibState {
            lane_turrets_left: 3,
            ..Default::default()
        },
    };
    let mut t2 = t1.clone();

    for ev in events {
        let ev_name = ev.get("EventName").and_then(|v| v.as_str()).unwrap_or("");
        let ev_time = ev.get("EventTime").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let killer_raw = ev
            .get("KillerName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let killer_prefix = killer_raw.split('#').next().unwrap_or(&killer_raw);
        let killer_team = name_to_team
            .get(&killer_raw)
            .or_else(|| name_to_team.get(killer_prefix));
        let killer_is_ally = killer_team
            .map(|t| t.eq_ignore_ascii_case(my_team))
            .unwrap_or(false);

        match ev_name {
            "DragonKill" => {
                let dtype = ev
                    .get("DragonType")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let short_elem = short_dragon_element(dtype).to_string();
                if dtype.eq_ignore_ascii_case("Elder") {
                    elder_active = true;
                    last_dragon_type = "ELDER".into();
                } else {
                    if killer_is_ally {
                        ally_dragons = ally_dragons.saturating_add(1);
                        if !short_elem.is_empty() {
                            ally_dragon_elems.push(short_elem.clone());
                        }
                    } else if killer_team.is_some() {
                        enemy_dragons = enemy_dragons.saturating_add(1);
                        if !short_elem.is_empty() {
                            enemy_dragon_elems.push(short_elem.clone());
                        }
                    }
                    if ally_dragons >= 4 || enemy_dragons >= 4 {
                        elder_active = true;
                    }
                    last_dragon_type = short_elem;
                }
                last_dragon_kill = Some(ev_time);
            }
            "HordeKill" => {
                grub_kills = grub_kills.saturating_add(1);
            }
            "HeraldKill" => {
                herald_killed = true;
            }
            "BaronKill" => {
                last_baron_kill = Some(ev_time);
                if killer_is_ally {
                    ally_barons = ally_barons.saturating_add(1);
                } else if killer_team.is_some() {
                    enemy_barons = enemy_barons.saturating_add(1);
                }
            }
            "TurretKilled" => {
                if let Some(tid) = ev.get("TurretKilled").and_then(|v| v.as_str()) {
                    apply_turret_killed(tid, &mut t1, &mut t2);
                }
            }
            "InhibKilled" => {
                if let Some(iid) = ev.get("InhibKilled").and_then(|v| v.as_str()) {
                    apply_inhib_event(iid, ev_time, game_time, "killed", &mut t1, &mut t2);
                }
            }
            "InhibRespawningSoon" => {
                if let Some(iid) = ev.get("InhibRespawningSoon").and_then(|v| v.as_str()) {
                    apply_inhib_event(iid, ev_time, game_time, "soon", &mut t1, &mut t2);
                }
            }
            "InhibRespawned" => {
                if let Some(iid) = ev.get("InhibRespawned").and_then(|v| v.as_str()) {
                    apply_inhib_event(iid, ev_time, game_time, "respawned", &mut t1, &mut t2);
                }
            }
            _ => {}
        }
    }

    finalize_structures(&mut t1);
    finalize_structures(&mut t2);

    let dragon = {
        let (spawn_at, name) = if let Some(killed_at) = last_dragon_kill {
            let respawn = if elder_active { 360.0 } else { 300.0 };
            (
                killed_at + respawn,
                if elder_active { "ELDER" } else { "DRAGON" },
            )
        } else {
            (300.0, "DRAGON")
        };
        let rem = (spawn_at - game_time).max(0.0) as f32;
        ObjectiveTimer {
            name: name.into(),
            element: if elder_active {
                "ELDER".into()
            } else {
                last_dragon_type
            },
            alive: rem <= 0.5,
            countdown_secs: rem,
            ally_count: ally_dragons,
            enemy_count: enemy_dragons,
            ally_elements: ally_dragon_elems,
            enemy_elements: enemy_dragon_elems,
        }
    };

    let baron = {
        let (name, spawn_at, alive) = if let Some(killed_at) = last_baron_kill {
            let next = killed_at + 360.0;
            ("BARON", next, game_time >= next)
        } else if game_time >= 1200.0 {
            ("BARON", 1200.0, true)
        } else if game_time >= 840.0 {
            if herald_killed {
                ("BARON", 1200.0, false)
            } else {
                ("HERALD", 840.0, true)
            }
        } else if game_time >= 360.0 && grub_kills < 6 {
            ("GRUBS", 360.0, true)
        } else if game_time < 360.0 {
            ("GRUBS", 360.0, false)
        } else {
            ("HERALD", 840.0, false)
        };
        let rem = if alive {
            0.0
        } else {
            (spawn_at - game_time).max(0.0) as f32
        };
        ObjectiveTimer {
            name: name.into(),
            element: String::new(),
            alive,
            countdown_secs: rem,
            ally_count: ally_barons,
            enemy_count: enemy_barons,
            ally_elements: Vec::new(),
            enemy_elements: Vec::new(),
        }
    };

    if my_team.eq_ignore_ascii_case("CHAOS") {
        (dragon, baron, t2, t1)
    } else {
        (dragon, baron, t1, t2)
    }
}

fn apply_turret_killed(tid: &str, t1: &mut TeamStructures, t2: &mut TeamStructures) {
    let upper = tid.to_ascii_uppercase();
    let team = if upper.contains("_T1_") {
        t1
    } else if upper.contains("_T2_") {
        t2
    } else {
        return;
    };
    team.total_turrets_alive = team.total_turrets_alive.saturating_sub(1);

    if upper.contains("_C_01") || upper.contains("_C_02") {
        team.nexus_turrets_alive = team.nexus_turrets_alive.saturating_sub(1);
    } else if upper.contains("_L_") {
        team.inhib_top.lane_turrets_left = team.inhib_top.lane_turrets_left.saturating_sub(1);
    } else if upper.contains("_C_") {
        team.inhib_mid.lane_turrets_left = team.inhib_mid.lane_turrets_left.saturating_sub(1);
    } else if upper.contains("_R_") {
        team.inhib_bot.lane_turrets_left = team.inhib_bot.lane_turrets_left.saturating_sub(1);
    }
}

fn apply_inhib_event(
    iid: &str,
    ev_time: f64,
    game_time: f64,
    kind: &str,
    t1: &mut TeamStructures,
    t2: &mut TeamStructures,
) {
    let upper = iid.to_ascii_uppercase();
    let team = if upper.contains("_T1_") {
        t1
    } else if upper.contains("_T2_") {
        t2
    } else {
        return;
    };
    let inhib = if upper.contains("_L") {
        &mut team.inhib_top
    } else if upper.contains("_C") {
        &mut team.inhib_mid
    } else if upper.contains("_R") {
        &mut team.inhib_bot
    } else {
        return;
    };
    match kind {
        "killed" => {
            let rem = ((ev_time + 300.0) - game_time).max(0.0) as f32;
            inhib.down = rem > 0.5;
            inhib.respawn_secs = rem;
            inhib.respawning_soon = false;
        }
        "soon" => {
            if inhib.down {
                inhib.respawning_soon = true;
            }
        }
        "respawned" => {
            inhib.down = false;
            inhib.respawn_secs = 0.0;
            inhib.respawning_soon = false;
        }
        _ => {}
    }
}

fn finalize_structures(s: &mut TeamStructures) {
    let any_inhib_down = s.inhib_top.down || s.inhib_mid.down || s.inhib_bot.down;
    s.nexus_exposed = s.nexus_turrets_alive == 0 && any_inhib_down;
}

fn is_same_player(p: &Value, active_name: &str, active_game_name: &str) -> bool {
    for key in ["riotId", "summonerName", "riotIdGameName"] {
        if let Some(n) = p.get(key).and_then(|v| v.as_str()) {
            if !active_name.is_empty() && n.eq_ignore_ascii_case(active_name) {
                return true;
            }
            if !active_game_name.is_empty() && n.eq_ignore_ascii_case(active_game_name) {
                return true;
            }
        }
    }
    false
}

fn normalize_role(pos: &str) -> &'static str {
    match pos.to_ascii_uppercase().as_str() {
        "TOP" => "TOP",
        "JUNGLE" => "JNG",
        "MIDDLE" | "MID" => "MID",
        "BOTTOM" | "BOT" | "ADC" => "BOT",
        "UTILITY" | "SUPPORT" | "SUP" => "SUP",
        _ => "",
    }
}

fn role_order(role: &str) -> u8 {
    match role {
        "TOP" => 0,
        "JNG" => 1,
        "MID" => 2,
        "BOT" => 3,
        "SUP" => 4,
        _ => 5,
    }
}

fn sort_team_by_role(team: &mut [LolPlayerState]) {
    let has_any_role = team.iter().any(|p| !p.role.is_empty());
    if has_any_role {
        team.sort_by_key(|p| role_order(&p.role));
    }
    let defaults = ["TOP", "JNG", "MID", "BOT", "SUP"];
    for (i, p) in team.iter_mut().enumerate() {
        if p.role.is_empty() {
            if let Some(&r) = defaults.get(i) {
                p.role = r.into();
            }
        }
    }
}

/// Converts Riot's `rawChampionName` or `championName` into the Data Dragon image ID
/// (e.g. `"game_character_displayname_LeeSin"` -> `"LeeSin"`, `"Kai'Sa"` -> `"Kaisa"`).
pub fn resolve_ddragon_id(champion_name: &str, raw_champion_name: &str) -> String {
    if let Some(stripped) = raw_champion_name.strip_prefix("game_character_displayname_") {
        if !stripped.is_empty() {
            return normalize_ddragon_special(stripped);
        }
    }
    let clean: String = champion_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    normalize_ddragon_special(&clean)
}

fn normalize_ddragon_special(id: &str) -> String {
    match id.to_ascii_lowercase().as_str() {
        "wukong" => "MonkeyKing".into(),
        "kaisa" => "Kaisa".into(),
        "khazix" => "Khazix".into(),
        "chogath" => "Chogath".into(),
        "velkoz" => "Velkoz".into(),
        "kogmaw" => "KogMaw".into(),
        "reksai" => "RekSai".into(),
        "ksante" => "KSante".into(),
        "belveth" => "Belveth".into(),
        "renataglasc" | "renata" => "Renata".into(),
        "nunuwillump" | "nunu" => "Nunu".into(),
        "drmundo" => "DrMundo".into(),
        "masteryi" => "MasterYi".into(),
        "missfortune" => "MissFortune".into(),
        "tahmkench" => "TahmKench".into(),
        "twistedfate" => "TwistedFate".into(),
        "xinzhao" => "XinZhao".into(),
        "aurelionsol" => "AurelionSol".into(),
        "jarvaniv" => "JarvanIV".into(),
        "leesin" => "LeeSin".into(),
        "fiddlesticks" => "Fiddlesticks".into(),
        "leblanc" => "Leblanc".into(),
        _ => id.to_string(),
    }
}

fn shorten_champion(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if clean.len() <= 6 {
        clean.to_ascii_uppercase()
    } else {
        clean.chars().take(5).collect::<String>().to_ascii_uppercase()
    }
}

fn short_dragon_element(dtype: &str) -> &'static str {
    match dtype.to_ascii_lowercase().as_str() {
        "fire" | "infernal" => "FIRE",
        "water" | "ocean" => "OCEAN",
        "earth" | "mountain" => "MTN",
        "air" | "cloud" => "CLOUD",
        "hextech" => "HEX",
        "chemtech" => "CHEM",
        "elder" => "ELDER",
        _ => "",
    }
}

/// Estimates champion ultimate cooldown in seconds by champion + level (rank 1/2/3 at 6/11/16).
pub fn estimate_ult_cooldown_secs(champion: &str, level: u32) -> f32 {
    let rank = if level >= 16 {
        2
    } else if level >= 11 {
        1
    } else {
        0
    };
    let c = champion.to_ascii_lowercase();
    let table: [f32; 3] = match c.as_str() {
        "lux" | "ezreal" | "kassadin" | "corki" | "jayce" | "nidalee" | "elise" | "karma" => {
            [60.0, 50.0, 40.0]
        }
        "ahri" | "zed" | "yasuo" | "yone" | "riven" | "viego" | "darius" | "garen" => {
            [100.0, 85.0, 70.0]
        }
        "jinx" | "ashe" | "caitlyn" | "kaisa" | "kai'sa" | "vayne" | "lucian" | "jhin" => {
            [95.0, 80.0, 65.0]
        }
        "karthus" | "shen" | "galio" | "nocturne" | "malphite" | "amumu" | "orianna"
        | "kennen" | "seraphine" | "sona" => [140.0, 120.0, 100.0],
        _ => [110.0, 95.0, 80.0],
    };
    table[rank]
}

// ------------------------------------------------------------------ Data Dragon portrait cache

struct PortraitCache {
    version: Option<String>,
    version_fetching: bool,
    images: HashMap<String, Option<RgbaImage>>,
    inflight: HashSet<String>,
}

static PORTRAITS: LazyLock<Mutex<PortraitCache>> = LazyLock::new(|| {
    Mutex::new(PortraitCache {
        version: None,
        version_fetching: false,
        images: HashMap::new(),
        inflight: HashSet::new(),
    })
});

fn champion_cache_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|a| PathBuf::from(a).join("FastDeck").join("cache").join("champions"))
}

/// Non-blocking lookup of a champion's Data Dragon square portrait (`RgbaImage`).
/// Checks memory cache -> disk cache -> kicks off a lightweight background download once.
pub fn champion_portrait(ddragon_id: &str) -> Option<RgbaImage> {
    if ddragon_id.is_empty() {
        return None;
    }
    let id = ddragon_id.to_string();

    // 1. Check in-memory cache
    {
        let Ok(mut cache) = PORTRAITS.lock() else {
            return None;
        };
        if let Some(entry) = cache.images.get(&id) {
            return entry.clone();
        }

        // 2. Check local disk cache (fast ~0.1ms)
        if let Some(dir) = champion_cache_dir() {
            let path = dir.join(format!("{id}.png"));
            if let Ok(img) = image::open(&path) {
                let rgba = img.to_rgba8();
                cache.images.insert(id, Some(rgba.clone()));
                return Some(rgba);
            }
        }

        // 3. Kick off background fetch (never blocks render thread!)
        if cache.inflight.contains(&id) {
            return None;
        }
        cache.inflight.insert(id.clone());
        let known_ver = cache.version.clone();
        let need_ver = known_ver.is_none() && !cache.version_fetching;
        if need_ver {
            cache.version_fetching = true;
        }
        drop(cache);

        thread::spawn(move || {
            let ver = if let Some(v) = known_ver {
                Some(v)
            } else {
                let fetched = fetch_ddragon_version();
                if let Ok(mut c) = PORTRAITS.lock() {
                    c.version_fetching = false;
                    if let Some(ref v) = fetched {
                        c.version = Some(v.clone());
                    }
                    c.version.clone()
                } else {
                    fetched
                }
            };

            let loaded = ver.and_then(|v| {
                let path = format!("/cdn/{v}/img/champion/{id}.png");
                let bytes = winhttp_get_https("ddragon.leagueoflegends.com", &path)?;
                let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
                if let Some(dir) = champion_cache_dir() {
                    let _ = fs::create_dir_all(&dir);
                    let _ = fs::write(dir.join(format!("{id}.png")), &bytes);
                }
                Some(img)
            });

            if let Ok(mut c) = PORTRAITS.lock() {
                c.inflight.remove(&id);
                c.images.insert(id, loaded);
            }
        });
    }
    None
}

fn fetch_ddragon_version() -> Option<String> {
    let bytes = winhttp_get_https("ddragon.leagueoflegends.com", "/api/versions.json")?;
    let versions: Vec<String> = serde_json::from_slice(&bytes).ok()?;
    versions.into_iter().next()
}

fn build_demo_snapshot(elapsed: f64) -> LolSnapshot {
    let game_time = 22.0 * 60.0 + 15.0 + elapsed;
    let e_top_dead = (26.0 - (elapsed % 38.0)).max(0.0) as f32;
    let e_mid_dead = (34.0 - ((elapsed + 8.0) % 45.0)).max(0.0) as f32;
    let a_jng_dead = (18.0 - (elapsed % 32.0)).max(0.0) as f32;

    let dragon_rem = (102.0 - (elapsed % 120.0)).max(0.0) as f32;
    let inhib_rem = (198.0 - (elapsed % 210.0)).max(0.0) as f32;

    let gold = 2340.0 + (elapsed as f32 * 2.1);
    let cs = 184 + (elapsed as u32 / 8);

    LolSnapshot {
        connected: true,
        demo_mode: true,
        game_time_secs: game_time,
        map_number: 11,
        game_mode: "CLASSIC".into(),
        my_team: "ORDER".into(),
        my_champion: "Kai'Sa".into(),
        my_level: 13,
        current_gold: gold,
        my_cs: cs,
        cs_per_min: (cs as f64 / (game_time / 60.0)) as f32,
        my_kills: 7,
        my_deaths: 2,
        my_assists: 5,
        my_ward_score: 18.0,
        my_hp_pct: 86.0,
        ally_kills: 19,
        enemy_kills: 16,
        ally_item_gold: 39400,
        enemy_item_gold: 36800,
        dragon: ObjectiveTimer {
            name: "DRAGON".into(),
            element: "FIRE".into(),
            alive: dragon_rem <= 1.0,
            countdown_secs: dragon_rem,
            ally_count: 2,
            enemy_count: 1,
            ally_elements: vec!["FIRE".into(), "MTN".into()],
            enemy_elements: vec!["OCEAN".into()],
        },
        baron: ObjectiveTimer {
            name: "BARON".into(),
            element: String::new(),
            alive: true,
            countdown_secs: 0.0,
            ally_count: 0,
            enemy_count: 0,
            ally_elements: Vec::new(),
            enemy_elements: Vec::new(),
        },
        ally_structures: TeamStructures {
            nexus_turrets_alive: 2,
            nexus_exposed: false,
            total_turrets_alive: 7,
            inhib_top: InhibState {
                down: false,
                respawn_secs: 0.0,
                respawning_soon: false,
                lane_turrets_left: 0,
            },
            inhib_mid: InhibState {
                down: false,
                respawn_secs: 0.0,
                respawning_soon: false,
                lane_turrets_left: 2,
            },
            inhib_bot: InhibState {
                down: false,
                respawn_secs: 0.0,
                respawning_soon: false,
                lane_turrets_left: 1,
            },
        },
        enemy_structures: TeamStructures {
            nexus_turrets_alive: 1,
            nexus_exposed: false,
            total_turrets_alive: 4,
            inhib_top: InhibState {
                down: false,
                respawn_secs: 0.0,
                respawning_soon: false,
                lane_turrets_left: 1,
            },
            inhib_mid: InhibState {
                down: inhib_rem > 1.0,
                respawn_secs: inhib_rem,
                respawning_soon: inhib_rem < 15.0 && inhib_rem > 1.0,
                lane_turrets_left: 0,
            },
            inhib_bot: InhibState {
                down: false,
                respawn_secs: 0.0,
                respawning_soon: false,
                lane_turrets_left: 1,
            },
        },
        enemies: vec![
            LolPlayerState {
                champion: "Darius".into(),
                ddragon_id: "Darius".into(),
                short_name: "DARIUS".into(),
                role: "TOP".into(),
                level: 14,
                is_dead: e_top_dead > 0.5,
                respawn_secs: e_top_dead,
                is_enemy: true,
                is_me: false,
                kills: 4,
                deaths: 3,
                assists: 2,
                cs: 176,
                ward_score: 10.0,
                item_gold: 8100,
                ult_remaining_secs: Some(0.0),
                ult_max_secs: 90.0,
            },
            LolPlayerState {
                champion: "Lee Sin".into(),
                ddragon_id: "LeeSin".into(),
                short_name: "LEESIN".into(),
                role: "JNG".into(),
                level: 12,
                is_dead: false,
                respawn_secs: 0.0,
                is_enemy: true,
                is_me: false,
                kills: 3,
                deaths: 4,
                assists: 6,
                cs: 132,
                ward_score: 21.0,
                item_gold: 7200,
                ult_remaining_secs: Some(0.0),
                ult_max_secs: 95.0,
            },
            LolPlayerState {
                champion: "Ahri".into(),
                ddragon_id: "Ahri".into(),
                short_name: "AHRI".into(),
                role: "MID".into(),
                level: 13,
                is_dead: e_mid_dead > 0.5,
                respawn_secs: e_mid_dead,
                is_enemy: true,
                is_me: false,
                kills: 5,
                deaths: 3,
                assists: 4,
                cs: 181,
                ward_score: 14.0,
                item_gold: 8400,
                ult_remaining_secs: Some(0.0),
                ult_max_secs: 85.0,
            },
            LolPlayerState {
                champion: "Jinx".into(),
                ddragon_id: "Jinx".into(),
                short_name: "JINX".into(),
                role: "BOT".into(),
                level: 12,
                is_dead: false,
                respawn_secs: 0.0,
                is_enemy: true,
                is_me: false,
                kills: 4,
                deaths: 4,
                assists: 3,
                cs: 170,
                ward_score: 9.0,
                item_gold: 8200,
                ult_remaining_secs: Some(0.0),
                ult_max_secs: 80.0,
            },
            LolPlayerState {
                champion: "Thresh".into(),
                ddragon_id: "Thresh".into(),
                short_name: "THRESH".into(),
                role: "SUP".into(),
                level: 10,
                is_dead: false,
                respawn_secs: 0.0,
                is_enemy: true,
                is_me: false,
                kills: 0,
                deaths: 5,
                assists: 11,
                cs: 28,
                ward_score: 42.0,
                item_gold: 4900,
                ult_remaining_secs: Some(0.0),
                ult_max_secs: 110.0,
            },
        ],
        allies: vec![
            LolPlayerState {
                champion: "Garen".into(),
                ddragon_id: "Garen".into(),
                short_name: "GAREN".into(),
                role: "TOP".into(),
                level: 14,
                is_dead: false,
                respawn_secs: 0.0,
                is_enemy: false,
                is_me: false,
                kills: 3,
                deaths: 2,
                assists: 4,
                cs: 188,
                ward_score: 11.0,
                item_gold: 8200,
                ult_remaining_secs: Some(0.0),
                ult_max_secs: 85.0,
            },
            LolPlayerState {
                champion: "Vi".into(),
                ddragon_id: "Vi".into(),
                short_name: "VI".into(),
                role: "JNG".into(),
                level: 13,
                is_dead: a_jng_dead > 0.5,
                respawn_secs: a_jng_dead,
                is_enemy: false,
                is_me: false,
                kills: 5,
                deaths: 3,
                assists: 8,
                cs: 146,
                ward_score: 23.0,
                item_gold: 8600,
                ult_remaining_secs: Some(0.0),
                ult_max_secs: 100.0,
            },
            LolPlayerState {
                champion: "Lux".into(),
                ddragon_id: "Lux".into(),
                short_name: "LUX".into(),
                role: "MID".into(),
                level: 13,
                is_dead: false,
                respawn_secs: 0.0,
                is_enemy: false,
                is_me: false,
                kills: 4,
                deaths: 2,
                assists: 9,
                cs: 168,
                ward_score: 17.0,
                item_gold: 8400,
                ult_remaining_secs: Some(0.0),
                ult_max_secs: 50.0,
            },
            LolPlayerState {
                champion: "Kai'Sa".into(),
                ddragon_id: "Kaisa".into(),
                short_name: "KAISA".into(),
                role: "BOT".into(),
                level: 13,
                is_dead: false,
                respawn_secs: 0.0,
                is_enemy: false,
                is_me: true,
                kills: 7,
                deaths: 2,
                assists: 5,
                cs,
                ward_score: 18.0,
                item_gold: 9100,
                ult_remaining_secs: Some(0.0),
                ult_max_secs: 80.0,
            },
            LolPlayerState {
                champion: "Leona".into(),
                ddragon_id: "Leona".into(),
                short_name: "LEONA".into(),
                role: "SUP".into(),
                level: 11,
                is_dead: false,
                respawn_secs: 0.0,
                is_enemy: false,
                is_me: false,
                kills: 0,
                deaths: 3,
                assists: 14,
                cs: 31,
                ward_score: 46.0,
                item_gold: 5100,
                ult_remaining_secs: Some(0.0),
                ult_max_secs: 95.0,
            },
        ],
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Fetches a JSON endpoint from Riot's local HTTPS Live Client Data API on `127.0.0.1:port`.
/// Ignores the localhost self-signed Riot certificate and uses tight timeouts so idle cost is ~0.
fn winhttp_get_localhost_https(port: u16, path: &str) -> Option<Vec<u8>> {
    winhttp_get_raw("127.0.0.1", port, path, true, false)
}

/// Fetches a public HTTPS resource (e.g. Riot Data Dragon versions & champion icons).
fn winhttp_get_https(host: &str, path: &str) -> Option<Vec<u8>> {
    winhttp_get_raw(host, 443, path, false, true)
}

fn winhttp_get_raw(
    host: &str,
    port: u16,
    path: &str,
    ignore_cert: bool,
    use_proxy: bool,
) -> Option<Vec<u8>> {
    unsafe {
        let ua = wide_null("FastDeck-LoL/1.0");
        let access = if use_proxy {
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
        } else {
            WINHTTP_ACCESS_TYPE_NO_PROXY
        };
        let session = WinHttpOpen(ua.as_ptr(), access, null(), null(), 0);
        if session.is_null() {
            return None;
        }
        if ignore_cert {
            WinHttpSetTimeouts(session, 250, 250, 350, 500);
        } else {
            WinHttpSetTimeouts(session, 2000, 3000, 3000, 5000);
        }

        let host_w = wide_null(host);
        let conn = WinHttpConnect(session, host_w.as_ptr(), port, 0);
        if conn.is_null() {
            WinHttpCloseHandle(session);
            return None;
        }

        let method = wide_null("GET");
        let path_w = wide_null(path);
        let req = WinHttpOpenRequest(
            conn,
            method.as_ptr(),
            path_w.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        );
        if req.is_null() {
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return None;
        }

        if ignore_cert {
            let sec_flags: u32 = SECURITY_FLAG_IGNORE_UNKNOWN_CA
                | SECURITY_FLAG_IGNORE_CERT_CN_INVALID
                | SECURITY_FLAG_IGNORE_CERT_DATE_INVALID
                | SECURITY_FLAG_IGNORE_CERT_WRONG_USAGE;
            WinHttpSetOption(
                req,
                WINHTTP_OPTION_SECURITY_FLAGS,
                &sec_flags as *const u32 as *const _,
                std::mem::size_of::<u32>() as u32,
            );
        }

        let ok = WinHttpSendRequest(req, null(), 0, null_mut(), 0, 0, 0) != 0
            && WinHttpReceiveResponse(req, null_mut()) != 0;
        if !ok {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return None;
        }

        let mut status_code: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status_code as *mut u32 as *mut _,
            &mut status_len,
            null_mut(),
        );
        if status_code != 200 {
            WinHttpCloseHandle(req);
            WinHttpCloseHandle(conn);
            WinHttpCloseHandle(session);
            return None;
        }

        let mut body = Vec::with_capacity(16384);
        let mut guard_iters = 0usize;
        loop {
            guard_iters += 1;
            if guard_iters > 256 || body.len() > 2 * 1024 * 1024 {
                break;
            }
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req, &mut avail) == 0 || avail == 0 {
                break;
            }
            let chunk = (avail as usize).min(65536);
            let old = body.len();
            body.resize(old + chunk, 0);
            let mut read: u32 = 0;
            if WinHttpReadData(req, body[old..].as_mut_ptr() as *mut _, chunk as u32, &mut read)
                == 0
            {
                body.truncate(old);
                break;
            }
            body.truncate(old + read as usize);
        }

        WinHttpCloseHandle(req);
        WinHttpCloseHandle(conn);
        WinHttpCloseHandle(session);
        if body.is_empty() {
            None
        } else {
            Some(body)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_live_client_data_objectives_inhibs_and_timers() {
        let sample = serde_json::json!({
            "activePlayer": {
                "riotId": "Summoner#NA1",
                "riotIdGameName": "Summoner",
                "currentGold": 1485.5,
                "level": 11,
                "championStats": { "currentHealth": 900.0, "maxHealth": 1200.0 }
            },
            "allPlayers": [
                {
                    "championName": "Kai'Sa",
                    "rawChampionName": "game_character_displayname_Kaisa",
                    "riotId": "Summoner#NA1",
                    "team": "ORDER",
                    "position": "BOTTOM",
                    "level": 11,
                    "isDead": false,
                    "respawnTimer": 0.0,
                    "scores": { "creepScore": 150, "kills": 5, "deaths": 1, "assists": 4, "wardScore": 12.0 },
                    "items": [ { "itemID": 6672, "price": 3100, "count": 1 } ]
                },
                {
                    "championName": "Darius",
                    "rawChampionName": "game_character_displayname_Darius",
                    "riotId": "EnemyTop#NA1",
                    "team": "CHAOS",
                    "position": "TOP",
                    "level": 12,
                    "isDead": true,
                    "respawnTimer": 27.4,
                    "scores": { "creepScore": 140, "kills": 3, "deaths": 2, "assists": 1 }
                }
            ],
            "gameData": {
                "gameMode": "CLASSIC",
                "gameTime": 1100.0,
                "mapNumber": 11
            },
            "events": {
                "Events": [
                    { "EventName": "DragonKill", "EventTime": 900.0, "DragonType": "Fire", "KillerName": "Summoner" },
                    { "EventName": "TurretKilled", "EventTime": 1000.0, "TurretKilled": "Turret_T2_C_01_A" },
                    { "EventName": "InhibKilled", "EventTime": 1020.0, "InhibKilled": "Barracks_T2_C1" }
                ]
            }
        });

        let snap = parse_allgamedata(&sample).expect("should parse sample payload");
        assert!(snap.connected);
        assert_eq!(snap.my_cs, 150);
        assert_eq!(snap.current_gold as i32, 1485);
        assert_eq!(snap.my_kills, 5);
        assert_eq!(snap.ally_item_gold, 3100);
        assert_eq!(snap.allies[0].ddragon_id, "Kaisa");
        assert_eq!(snap.enemies.len(), 1);
        assert!(snap.enemies[0].is_dead);
        assert!((snap.enemies[0].respawn_secs - 27.4).abs() < 0.1);
        assert!((snap.dragon.countdown_secs - 100.0).abs() < 0.5);
        assert_eq!(snap.dragon.ally_count, 1);
        assert_eq!(snap.dragon.ally_elements, vec!["FIRE".to_string()]);
        assert_eq!(snap.enemy_structures.nexus_turrets_alive, 1);
        assert!(snap.enemy_structures.inhib_mid.down);
        assert!((snap.enemy_structures.inhib_mid.respawn_secs - 220.0).abs() < 0.5);

        // Smooth interpolation ticks death timer & dragon timer forward cleanly
        let adv = advance_snapshot(&snap, 5.0);
        assert!((adv.enemies[0].respawn_secs - 22.4).abs() < 0.1);
        assert!((adv.dragon.countdown_secs - 95.0).abs() < 0.5);
    }

    #[test]
    fn parses_secondscreen_mock_payload() {
        let path = std::path::Path::new(
            r"C:\Users\gscol\OneDrive\Documents\TouchDeck\touchdeck\tools\league-mock.json",
        );
        if !path.exists() {
            return;
        }
        let text = fs::read_to_string(path).unwrap();
        let json: Value = serde_json::from_str(&text).unwrap();
        let snap = parse_allgamedata(&json).expect("should parse 2ndScreen league-mock.json");
        assert_eq!(snap.allies.len(), 5);
        assert_eq!(snap.enemies.len(), 5);
        assert_eq!(snap.my_champion, "Ahri");
        assert_eq!(snap.my_cs, 203);
        assert_eq!(snap.current_gold as i32, 1287);
        assert_eq!(snap.dragon.ally_count, 2);
        assert_eq!(snap.dragon.enemy_count, 1);
        assert_eq!(snap.dragon.ally_elements, vec!["FIRE".to_string(), "MTN".to_string()]);
        assert_eq!(snap.dragon.enemy_elements, vec!["OCEAN".to_string()]);
        assert!(snap.enemies[2].is_dead); // Zed
        assert!(snap.enemy_structures.inhib_mid.down);
    }
}
