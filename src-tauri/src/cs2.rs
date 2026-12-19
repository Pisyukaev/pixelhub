//! Counter-Strike 2 Game State Integration (GSI).
//!
//! CS2 posts the game state as JSON to every `gamestate_integration_*.cfg` in
//! `<cs2>/game/csgo/cfg/`. The shared HTTP server, Steam library discovery,
//! and config installer live in `gsi.rs`.
//!
//! Their values are `{cs2_*}` placeholders, drawn by the device and served by
//! `live_screen.rs` through `placeholder_value` below, so they update without
//! re-sending pictures.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::gsi::{self, GameInstallSpec, GsiStore, BAR_SEGMENTS};

/// Fixed, because it is written into the game's config file.
pub const GSI_PORT: u16 = 47632;
const CONFIG_FILE_NAME: &str = "gamestate_integration_divoom_monitor.cfg";

pub const INSTALL_SPEC: GameInstallSpec = GameInstallSpec {
    game_dir: "Counter-Strike Global Offensive",
    marker_rel: &["game", "csgo"],
    config_rel: &["game", "csgo", "cfg", CONFIG_FILE_NAME],
    port: GSI_PORT,
    config_body: gsi_config,
};

const ACTIVE_MAP_PHASES: &[&str] = &["warmup", "live", "intermission"];

const DEFAULT_FREEZETIME_SECS: u64 = 15;
const DEFAULT_ROUND_SECS: u64 = 115;
const DEFAULT_BOMB_SECS: u64 = 40;

/// Keys of the `{cs2_*}` placeholders. Must match CS2_VALUES in src/constants.ts.
pub const VALUE_KEYS: &[&str] = &[
    "cs2_hp",
    "cs2_hp_bar",
    "cs2_armor",
    "cs2_armor_bar",
    "cs2_armor_type",
    "cs2_money",
    "cs2_equip",
    "cs2_weapon",
    "cs2_ammo",
    "cs2_ammo_clip",
    "cs2_ammo_reserve",
    "cs2_kills",
    "cs2_deaths",
    "cs2_assists",
    "cs2_mvps",
    "cs2_score",
    "cs2_round_kills",
    "cs2_ct",
    "cs2_t",
    "cs2_round",
    "cs2_map",
    "cs2_bomb",
    "cs2_phase",
    "cs2_timer",
];

/// What the screens show; fields keep their snake_case names on the JS side
/// (src/types/games.ts).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Cs2Game {
    /// A match or warmup is active (not in the main menu or gameover).
    pub active: bool,
    pub map_name: String,
    pub map_phase: Option<String>,
    pub round: u32,
    pub round_phase: Option<String>,
    pub round_win_team: Option<String>,
    pub ct_score: u32,
    pub t_score: u32,
    /// `"CT"` or `"T"`.
    pub team: Option<String>,
    pub health: u32,
    pub armor: u32,
    pub helmet: bool,
    pub defusekit: bool,
    pub flashed: u32,
    pub money: u32,
    pub equip_value: u32,
    pub round_kills: u32,
    pub round_killhs: u32,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub mvps: u32,
    pub score: u32,
    /// Active weapon internal name, e.g. `weapon_ak47`.
    pub weapon: String,
    pub weapon_type: Option<String>,
    pub ammo_clip: Option<u32>,
    pub ammo_clip_max: Option<u32>,
    pub ammo_reserve: Option<u32>,
    /// `"planted"`, `"defusing"`, `"defused"`, `"exploded"`, `"carried"`, `"dropped"`.
    pub bomb_state: Option<String>,
    pub timer_phase: Option<String>,
    pub timer_seconds: Option<u32>,
    #[serde(skip)]
    pub timer_deadline: Option<Instant>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Cs2Status {
    pub listening: bool,
    pub port: u16,
    pub error: Option<String>,
    pub connected: bool,
    pub game: Cs2Game,
    /// Current text of every `{cs2_*}` placeholder, as the device shows it.
    pub values: BTreeMap<String, String>,
}

static STORE: GsiStore<Cs2Game> = GsiStore::new();

fn with_live_timer(mut game: Cs2Game, now: Instant) -> Cs2Game {
    if let Some(deadline) = game.timer_deadline {
        game.timer_seconds = Some(remaining_seconds(deadline, now));
    }
    game
}

fn remaining_seconds(deadline: Instant, now: Instant) -> u32 {
    let ms = deadline.saturating_duration_since(now).as_millis();
    ((ms + 999) / 1000) as u32
}

pub fn status() -> Cs2Status {
    let now = Instant::now();
    let game = STORE.current_game().map(|g| with_live_timer(g, now));
    let connected = game.is_some();
    let game = game.unwrap_or_default();
    let values = VALUE_KEYS
        .iter()
        .map(|key| {
            let value = game_value(key, &game).flatten().unwrap_or_else(|| "--".into());
            (key.to_string(), value)
        })
        .collect();
    let (listening, error) = STORE.server_info();
    Cs2Status {
        listening,
        port: GSI_PORT,
        error,
        connected,
        game,
        values,
    }
}

pub async fn start_gsi_server() {
    STORE.start_server(GSI_PORT, parse_payload).await;
}

// ---------------------------------------------------------------------------
// Placeholders
// ---------------------------------------------------------------------------

/// For gsi.rs / live_screen.rs: `None` if `key` is not a CS2 placeholder,
/// `Some(None)` when there is no game data.
pub fn placeholder_value(key: &str) -> Option<Option<String>> {
    if !VALUE_KEYS.contains(&key) {
        return None;
    }
    match STORE.current_game() {
        Some(game) => game_value(key, &with_live_timer(game, Instant::now())),
        None => Some(None),
    }
}

fn current_round_number(g: &Cs2Game) -> u32 {
    if g.round_phase.as_deref() == Some("over") {
        g.round.max(1)
    } else {
        g.round.saturating_add(1)
    }
}

fn game_value(key: &str, g: &Cs2Game) -> Option<Option<String>> {
    let n = |v: u32| Some(v.to_string());
    Some(match key {
        // Numbers stay strictly digits-only so Times Gate font 20 renders them cleanly.
        "cs2_hp" => n(g.health),
        "cs2_hp_bar" => Some(gsi::progress_bar(g.health, 100, BAR_SEGMENTS)),
        "cs2_armor" => n(g.armor),
        "cs2_armor_bar" => Some(gsi::progress_bar(g.armor, 100, BAR_SEGMENTS)),
        "cs2_armor_type" => Some(
            if g.armor == 0 {
                "NONE"
            } else if g.helmet {
                "KEVLAR + HELM"
            } else {
                "KEVLAR"
            }
            .to_string(),
        ),
        "cs2_money" => n(g.money),
        "cs2_equip" => n(g.equip_value),
        "cs2_weapon" => (!g.weapon.is_empty()).then(|| weapon_display_name(&g.weapon)),
        "cs2_ammo" => match (g.ammo_clip, g.ammo_reserve) {
            (Some(clip), Some(reserve)) => Some(format!("{}/{}", clip, reserve)),
            (Some(clip), None) => Some(clip.to_string()),
            _ => None,
        },
        "cs2_ammo_clip" => g.ammo_clip.map(|v| v.to_string()),
        "cs2_ammo_reserve" => g.ammo_reserve.map(|v| v.to_string()),
        "cs2_kills" => n(g.kills),
        "cs2_deaths" => n(g.deaths),
        "cs2_assists" => n(g.assists),
        "cs2_mvps" => n(g.mvps),
        "cs2_score" => n(g.score),
        "cs2_round_kills" => n(g.round_kills),
        "cs2_ct" => n(g.ct_score),
        "cs2_t" => n(g.t_score),
        "cs2_round" => n(current_round_number(g)),
        "cs2_map" => (!g.map_name.is_empty()).then(|| map_display_name(&g.map_name)),
        "cs2_bomb" => Some(match g.bomb_state.as_deref() {
            Some("planted") => "PLANTED".into(),
            Some("defusing") => "DEFUSING".into(),
            Some("defused") => "DEFUSED".into(),
            Some("exploded") => "EXPLODED".into(),
            Some("carried") => "CARRIED".into(),
            Some("dropped") => "DROPPED".into(),
            _ => "--".into(),
        }),
        "cs2_phase" => Some(match g.bomb_state.as_deref() {
            Some("planted") => "BOMB!".into(),
            Some("defusing") => "DEFUSING".into(),
            Some("defused") => "DEFUSED".into(),
            Some("exploded") => "BOOM".into(),
            _ => match (g.map_phase.as_deref(), g.round_phase.as_deref()) {
                (Some("warmup"), _) => "WARMUP".into(),
                (_, Some("freezetime")) => "BUY TIME".into(),
                (_, Some("live")) => "LIVE".into(),
                (_, Some("over")) => "ROUND OVER".into(),
                (Some("intermission"), _) => "HALFTIME".into(),
                _ => "--".into(),
            },
        }),
        "cs2_timer" => Some(match g.timer_seconds {
            Some(secs) => gsi::format_clock(secs as i64),
            None => match (
                g.bomb_state.as_deref(),
                g.map_phase.as_deref(),
                g.round_phase.as_deref(),
            ) {
                (Some("defused"), _, _) => "DEFUSED".into(),
                (Some("exploded"), _, _) => "BOOM".into(),
                (_, Some("warmup"), _) => "WARMUP".into(),
                (_, _, Some("over")) => "OVER".into(),
                _ => "--:--".into(),
            },
        }),
        _ => return None,
    })
}

/// Concise weapon names (≤ 12 chars) for 128 × 128 LCDs.
pub fn weapon_display_name(internal: &str) -> String {
    let short = internal.trim_start_matches("weapon_");
    let known = match short {
        "ak47" => "AK-47",
        "m4a1" => "M4A4",
        "m4a1_silencer" => "M4A1-S",
        "awp" => "AWP",
        "aug" => "AUG",
        "famas" => "FAMAS",
        "galilar" => "Galil AR",
        "sg556" => "SG 553",
        "ssg08" => "SSG 08",
        "g3sg1" => "G3SG1",
        "scar20" => "SCAR-20",
        "deagle" => "Deagle",
        "usp_silencer" => "USP-S",
        "hkp2000" => "P2000",
        "glock" => "Glock-18",
        "p250" => "P250",
        "fiveseven" => "Five-SeveN",
        "tec9" => "Tec-9",
        "cz75a" => "CZ75-Auto",
        "elite" => "Dualies",
        "revolver" => "R8 Revolver",
        "mac10" => "MAC-10",
        "mp9" => "MP9",
        "mp7" => "MP7",
        "mp5sd" => "MP5-SD",
        "ump45" => "UMP-45",
        "p90" => "P90",
        "bizon" => "PP-Bizon",
        "nova" => "Nova",
        "xm1014" => "XM1014",
        "mag7" => "MAG-7",
        "sawedoff" => "Sawed-Off",
        "m249" => "M249",
        "negev" => "Negev",
        "taser" => "Zeus x27",
        "c4" => "C4",
        "flashbang" => "Flashbang",
        "smokegrenade" => "Smoke",
        "hegrenade" => "HE Grenade",
        "molotov" => "Molotov",
        "incgrenade" => "Incendiary",
        "decoy" => "Decoy",
        _ if short.starts_with("knife") || short == "bayonet" => "Knife",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    title_case(short)
}

/// `workshop/12345/de_dust2` → `Dust 2`, `de_mirage` → `Mirage`.
pub fn map_display_name(internal: &str) -> String {
    let base = internal.rsplit('/').next().unwrap_or(internal);
    let stripped = base
        .strip_prefix("de_")
        .or_else(|| base.strip_prefix("cs_"))
        .or_else(|| base.strip_prefix("ar_"))
        .or_else(|| base.strip_prefix("gg_"))
        .or_else(|| base.strip_prefix("aim_"))
        .unwrap_or(base);
    match stripped {
        "dust2" => "Dust 2".into(),
        "dust" => "Dust".into(),
        "cbble" => "Cobblestone".into(),
        other => title_case(other),
    }
}

fn title_case(raw: &str) -> String {
    raw.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(c) => c.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------------------
// GSI payload & config
// ---------------------------------------------------------------------------

fn parse_f64_value(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
}

fn opt_u32(v: &Value) -> Option<u32> {
    v.as_u64().map(|n| n.min(u32::MAX as u64) as u32)
}

fn active_weapon(weapons: &Value) -> (String, Option<String>, Option<u32>, Option<u32>, Option<u32>) {
    let Some(map) = weapons.as_object() else {
        return (String::new(), None, None, None, None);
    };
    let chosen = map
        .values()
        .find(|w| matches!(w["state"].as_str(), Some("active") | Some("reloading")))
        .or_else(|| map.values().next());
    let Some(w) = chosen else {
        return (String::new(), None, None, None, None);
    };
    (
        w["name"].as_str().unwrap_or("").to_string(),
        w["type"].as_str().map(str::to_string),
        opt_u32(&w["ammo_clip"]),
        opt_u32(&w["ammo_clip_max"]),
        opt_u32(&w["ammo_reserve"]),
    )
}

fn resolve_timer(
    payload: &Value,
    map_phase: Option<&str>,
    round_phase: Option<&str>,
    round: u32,
    bomb_state: Option<&str>,
    prev: Option<&Cs2Game>,
    now: Instant,
) -> (Option<String>, Option<Instant>) {
    // 1. Native phase_countdowns (sent in spectator/GOTV or when enabled).
    let pc = &payload["phase_countdowns"];
    if let Some(secs) = parse_f64_value(&pc["phase_ends_in"]) {
        let phase = pc["phase"]
            .as_str()
            .map(str::to_string)
            .or_else(|| round_phase.map(str::to_string));
        return (phase, Some(now + Duration::from_secs_f64(secs.max(0.0))));
    }

    // 2. Native bomb.countdown (when present).
    if let Some(secs) = parse_f64_value(&payload["bomb"]["countdown"]) {
        let phase = if bomb_state == Some("defusing") {
            "defuse"
        } else {
            "bomb"
        };
        return (Some(phase.into()), Some(now + Duration::from_secs_f64(secs.max(0.0))));
    }

    // 3. Transition-based fallback when Valve omits phase_countdowns for live players.
    match bomb_state {
        Some("planted") => {
            let keep = prev
                .filter(|p| p.bomb_state.as_deref() == Some("planted") || p.bomb_state.as_deref() == Some("defusing"))
                .and_then(|p| p.timer_deadline);
            let deadline = keep.unwrap_or_else(|| now + Duration::from_secs(DEFAULT_BOMB_SECS));
            return (Some("bomb".into()), Some(deadline));
        }
        Some("defusing") => {
            let keep = prev
                .filter(|p| p.bomb_state.as_deref() == Some("planted") || p.bomb_state.as_deref() == Some("defusing"))
                .and_then(|p| p.timer_deadline);
            let deadline = keep.unwrap_or_else(|| now + Duration::from_secs(DEFAULT_BOMB_SECS));
            return (Some("defuse".into()), Some(deadline));
        }
        Some("defused") => return (Some("defused".into()), None),
        Some("exploded") => return (Some("exploded".into()), None),
        _ => {}
    }

    if map_phase == Some("warmup") {
        return (Some("warmup".into()), None);
    }

    match round_phase {
        Some("freezetime") => {
            let same = prev.is_some_and(|p| p.round_phase.as_deref() == Some("freezetime") && p.round == round);
            let deadline = if same {
                prev.and_then(|p| p.timer_deadline)
            } else {
                Some(now + Duration::from_secs(DEFAULT_FREEZETIME_SECS))
            };
            (Some("freezetime".into()), deadline)
        }
        Some("live") => {
            let same = prev.is_some_and(|p| {
                p.round_phase.as_deref() == Some("live")
                    && p.round == round
                    && !matches!(p.bomb_state.as_deref(), Some("planted") | Some("defusing"))
            });
            let deadline = if same {
                prev.and_then(|p| p.timer_deadline)
            } else {
                Some(now + Duration::from_secs(DEFAULT_ROUND_SECS))
            };
            (Some("live".into()), deadline)
        }
        Some("over") => (Some("over".into()), None),
        _ => (None, None),
    }
}

pub fn parse_payload(payload: &Value, prev: Option<&Cs2Game>, now: Instant) -> Cs2Game {
    let map = &payload["map"];
    let round_obj = &payload["round"];
    let player = &payload["player"];
    let state = &player["state"];
    let stats = &player["match_stats"];

    let num = |v: &Value| opt_u32(v).unwrap_or(0);

    let map_name = map["name"].as_str().unwrap_or("").to_string();
    let map_phase = map["phase"].as_str().map(str::to_string);
    let round = num(&map["round"]);
    let round_phase = round_obj["phase"].as_str().map(str::to_string);
    let round_win_team = round_obj["win_team"].as_str().map(str::to_string);
    let activity = player["activity"].as_str();

    let active = map_phase
        .as_deref()
        .is_some_and(|p| ACTIVE_MAP_PHASES.contains(&p))
        && activity != Some("menu");

    let bomb_state = payload["bomb"]["state"]
        .as_str()
        .or_else(|| round_obj["bomb"].as_str())
        .map(str::to_string);

    let (weapon, weapon_type, ammo_clip, ammo_clip_max, ammo_reserve) =
        active_weapon(&player["weapons"]);

    let (timer_phase, timer_deadline) = resolve_timer(
        payload,
        map_phase.as_deref(),
        round_phase.as_deref(),
        round,
        bomb_state.as_deref(),
        prev,
        now,
    );
    let timer_seconds = timer_deadline.map(|d| remaining_seconds(d, now));

    Cs2Game {
        active,
        map_name,
        map_phase,
        round,
        round_phase,
        round_win_team,
        ct_score: num(&map["team_ct"]["score"]),
        t_score: num(&map["team_t"]["score"]),
        team: player["team"].as_str().map(str::to_string),
        health: num(&state["health"]),
        armor: num(&state["armor"]),
        helmet: state["helmet"].as_bool().unwrap_or(false),
        defusekit: state["defusekit"].as_bool().unwrap_or(false),
        flashed: num(&state["flashed"]),
        money: num(&state["money"]),
        equip_value: num(&state["equip_value"]),
        round_kills: num(&state["round_kills"]),
        round_killhs: num(&state["round_killhs"]),
        kills: num(&stats["kills"]),
        deaths: num(&stats["deaths"]),
        assists: num(&stats["assists"]),
        mvps: num(&stats["mvps"]),
        score: num(&stats["score"]),
        weapon,
        weapon_type,
        ammo_clip,
        ammo_clip_max,
        ammo_reserve,
        bomb_state,
        timer_phase,
        timer_seconds,
        timer_deadline,
    }
}

fn gsi_config(port: u16) -> String {
    format!(
        r#""PixelHub"
{{
    "uri"           "http://127.0.0.1:{port}/"
    "timeout"       "5.0"
    "buffer"        "0.1"
    "throttle"      "0.5"
    "heartbeat"     "10.0"
    "data"
    {{
        "provider"            "1"
        "map"                 "1"
        "round"               "1"
        "player_id"           "1"
        "player_state"        "1"
        "player_weapons"      "1"
        "player_match_stats"  "1"
        "phase_countdowns"    "1"
        "bomb"                "1"
    }}
}}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::net::TcpListener;

    fn live_payload() -> Value {
        json!({
            "provider": { "name": "Counter-Strike: Global Offensive", "appid": 730 },
            "map": {
                "name": "de_mirage",
                "phase": "live",
                "round": 11,
                "team_ct": { "score": 7 },
                "team_t": { "score": 4 }
            },
            "round": { "phase": "live" },
            "phase_countdowns": { "phase": "live", "phase_ends_in": "85.4" },
            "player": {
                "team": "CT",
                "activity": "playing",
                "state": {
                    "health": 82,
                    "armor": 95,
                    "helmet": true,
                    "defusekit": true,
                    "flashed": 0,
                    "money": 4350,
                    "equip_value": 5100,
                    "round_kills": 2,
                    "round_killhs": 1
                },
                "match_stats": {
                    "kills": 14,
                    "deaths": 8,
                    "assists": 3,
                    "mvps": 2,
                    "score": 31
                },
                "weapons": {
                    "weapon_0": {
                        "name": "weapon_knife_karambit",
                        "type": "Knife",
                        "state": "holstered"
                    },
                    "weapon_1": {
                        "name": "weapon_m4a1_silencer",
                        "type": "Rifle",
                        "state": "active",
                        "ammo_clip": 16,
                        "ammo_clip_max": 20,
                        "ammo_reserve": 60
                    }
                }
            }
        })
    }

    #[test]
    fn parses_live_match_and_active_weapon() {
        let now = Instant::now();
        let g = parse_payload(&live_payload(), None, now);
        assert!(g.active);
        assert_eq!(g.map_name, "de_mirage");
        assert_eq!((g.ct_score, g.t_score, g.round), (7, 4, 11));
        assert_eq!(g.team.as_deref(), Some("CT"));
        assert_eq!((g.health, g.armor, g.helmet, g.defusekit), (82, 95, true, true));
        assert_eq!((g.money, g.equip_value), (4350, 5100));
        assert_eq!((g.kills, g.deaths, g.assists, g.mvps, g.score), (14, 8, 3, 2, 31));
        assert_eq!(g.weapon, "weapon_m4a1_silencer");
        assert_eq!((g.ammo_clip, g.ammo_reserve), (Some(16), Some(60)));
        assert_eq!(g.timer_seconds, Some(86));
    }

    #[test]
    fn menu_and_gameover_are_inactive() {
        let now = Instant::now();
        assert!(!parse_payload(&json!({ "provider": { "appid": 730 } }), None, now).active);

        let mut menu = live_payload();
        menu["player"]["activity"] = json!("menu");
        assert!(!parse_payload(&menu, None, now).active);

        let mut over = live_payload();
        over["map"]["phase"] = json!("gameover");
        assert!(!parse_payload(&over, None, now).active);

        let mut warmup = live_payload();
        warmup["map"]["phase"] = json!("warmup");
        assert!(parse_payload(&warmup, None, now).active);
    }

    #[test]
    fn fallback_timer_tracks_round_and_bomb_transitions() {
        let t0 = Instant::now();
        let mut p = live_payload();
        p.as_object_mut().unwrap().remove("phase_countdowns");
        p["round"]["phase"] = json!("freezetime");

        let freeze = parse_payload(&p, None, t0);
        assert_eq!(freeze.timer_phase.as_deref(), Some("freezetime"));
        assert_eq!(freeze.timer_seconds, Some(15));

        // 5 seconds later, still same freezetime round: keeps original deadline.
        let t1 = t0 + Duration::from_secs(5);
        let freeze2 = parse_payload(&p, Some(&freeze), t1);
        assert_eq!(freeze2.timer_seconds, Some(10));

        // Transition to live.
        p["round"]["phase"] = json!("live");
        let live = parse_payload(&p, Some(&freeze2), t1);
        assert_eq!(live.timer_phase.as_deref(), Some("live"));
        assert_eq!(live.timer_seconds, Some(115));

        // Bomb planted: starts 40 s countdown.
        let t2 = t1 + Duration::from_secs(20);
        p["round"]["bomb"] = json!("planted");
        let planted = parse_payload(&p, Some(&live), t2);
        assert_eq!(planted.timer_phase.as_deref(), Some("bomb"));
        assert_eq!(planted.timer_seconds, Some(40));

        // 7 s later, defusing keeps the same bomb deadline.
        let t3 = t2 + Duration::from_secs(7);
        p["bomb"] = json!({ "state": "defusing" });
        let defusing = parse_payload(&p, Some(&planted), t3);
        assert_eq!(defusing.timer_phase.as_deref(), Some("defuse"));
        assert_eq!(defusing.timer_seconds, Some(33));

        // Defused clears deadline.
        p["bomb"] = json!({ "state": "defused" });
        let defused = parse_payload(&p, Some(&defusing), t3);
        assert_eq!(defused.timer_seconds, None);
        assert_eq!(defused.timer_phase.as_deref(), Some("defused"));
    }

    #[test]
    fn formats_all_values_and_digits_only_for_font20() {
        let g = parse_payload(&live_payload(), None, Instant::now());
        let v = |key| game_value(key, &g).flatten().unwrap();
        assert_eq!(v("cs2_hp"), "82");
        assert_eq!(v("cs2_armor"), "95");
        assert_eq!(v("cs2_armor_type"), "KEVLAR + HELM");
        assert_eq!(v("cs2_money"), "4350");
        assert_eq!(v("cs2_equip"), "5100");
        assert_eq!(v("cs2_weapon"), "M4A1-S");
        assert_eq!(v("cs2_ammo"), "16/60");
        assert_eq!(v("cs2_ammo_clip"), "16");
        assert_eq!(v("cs2_ammo_reserve"), "60");
        assert_eq!(v("cs2_round"), "12");
        assert_eq!(v("cs2_map"), "Mirage");
        assert_eq!(v("cs2_phase"), "LIVE");
        assert_eq!(v("cs2_timer"), "1:26");
        assert!(VALUE_KEYS.iter().all(|k| game_value(k, &g).is_some()));

        // Strict digits-only keys used with Times Gate font 20.
        for key in [
            "cs2_hp", "cs2_armor", "cs2_money", "cs2_equip",
            "cs2_ammo_clip", "cs2_ammo_reserve", "cs2_kills",
            "cs2_deaths", "cs2_assists", "cs2_ct", "cs2_t", "cs2_round",
        ] {
            assert!(v(key).chars().all(|c| c.is_ascii_digit()), "{} = {}", key, v(key));
        }
    }

    #[test]
    fn weapon_and_map_names() {
        assert_eq!(weapon_display_name("weapon_ak47"), "AK-47");
        assert_eq!(weapon_display_name("weapon_knife_butterfly"), "Knife");
        assert_eq!(weapon_display_name("weapon_smokegrenade"), "Smoke");
        assert_eq!(map_display_name("de_dust2"), "Dust 2");
        assert_eq!(map_display_name("workshop/123456/de_cache"), "Cache");
    }

    #[test]
    fn config_points_at_cs2_port() {
        let cfg = gsi_config(GSI_PORT);
        assert!(cfg.contains("\"uri\"           \"http://127.0.0.1:47632/\""));
        assert!(cfg.contains("\"phase_countdowns\"    \"1\""));
        assert!(cfg.contains("\"bomb\"                \"1\""));
    }

    #[tokio::test]
    async fn server_keeps_the_posted_state() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tauri::async_runtime::spawn(STORE.serve(listener, parse_payload));
        let body = live_payload().to_string();
        let client = reqwest::Client::new();
        let mut sent = false;
        for _ in 0..50 {
            if client
                .post(format!("http://127.0.0.1:{}/", port))
                .body(body.clone())
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                sent = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(sent, "CS2 GSI server did not answer");
        let st = status();
        assert!(st.connected && st.game.active);
        assert_eq!(st.values["cs2_weapon"], "M4A1-S");
        assert_eq!(placeholder_value("cs2_kills"), Some(Some("14".into())));
        assert!(crate::gsi::is_game_placeholder("cs2_hp"));
        assert_eq!(crate::gsi::placeholder_value("cs2_money"), Some(Some("4350".into())));
    }

    /// Manual check on a real Times Gate using exact canvas-rendered backgrounds
    /// exported to `DIVOOM_CS2_SCREENS_JSON`.
    ///
    /// Format of JSON file:
    /// `{ "payload": { ...GSI JSON... }, "screens": [{ "index": 0, "background": "data:image/png;base64,...", "texts": [...] }] }`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn cs2_screens_on_device() {
        dotenvy::dotenv().ok();
        let ip = std::env::var("DIVOOM_TEST_IP").expect("set DIVOOM_TEST_IP");
        let token = std::env::var("DIVOOM_LOCAL_TOKEN")
            .ok()
            .and_then(|t| t.trim().parse().ok());
        crate::divoom_api::set_local_token(&ip, token);
        let json_path = std::env::var("DIVOOM_CS2_SCREENS_JSON")
            .expect("set DIVOOM_CS2_SCREENS_JSON");
        let seconds: u64 = std::env::var("DIVOOM_TEST_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(30);

        let raw = std::fs::read_to_string(&json_path).expect("read DIVOOM_CS2_SCREENS_JSON");
        let spec: Value = serde_json::from_str(&raw).expect("parse JSON");

        // Feed the payload through the real CS2 GSI HTTP listener.
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tauri::async_runtime::spawn(STORE.serve(listener, parse_payload));
        let payload = if spec["payload"].is_object() {
            spec["payload"].clone()
        } else {
            live_payload()
        };
        let client = reqwest::Client::new();
        let mut ok = false;
        for _ in 0..50 {
            if client
                .post(format!("http://127.0.0.1:{}/", port))
                .body(payload.to_string())
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                ok = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(ok, "CS2 GSI server did not answer");

        let screens = spec["screens"].as_array().expect("screens array");
        for entry in screens {
            let index = entry["index"].as_u64().expect("screen index") as u32;
            let bg = entry["background"].as_str().expect("background").to_string();
            let texts: Vec<crate::live_screen::LiveText> =
                serde_json::from_value(entry["texts"].clone()).expect("LiveText[]");
            println!("Sending screen {} ({} live texts) to {}", index, texts.len(), ip);
            crate::live_screen::send_live_screen(ip.clone(), index, bg, texts, None)
                .await
                .expect("send_live_screen failed");
        }

        println!("Serving CS2 screens on {} for {}s...", ip, seconds);
        tokio::time::sleep(Duration::from_secs(seconds)).await;
    }
}
