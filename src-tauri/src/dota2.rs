//! Dota 2 Game State Integration (GSI).
//!
//! Dota 2 posts the game state as JSON to every endpoint listed in
//! `<dota>/game/dota/cfg/gamestate_integration/*.cfg`. The shared HTTP server,
//! Steam library discovery, and config installer live in `gsi.rs`.
//!
//! Their values are `{dota_*}` placeholders, drawn by the device and served by
//! `live_screen.rs` through `placeholder_value` below, so they update without
//! re-sending pictures.

use std::collections::BTreeMap;
use std::time::Instant;

use serde::Serialize;
use serde_json::Value;

use crate::gsi::{self, GameInstallSpec, GsiStore, BAR_SEGMENTS};

/// Fixed, because it is written into the game's config file.
pub const GSI_PORT: u16 = 47631;
const CONFIG_FILE_NAME: &str = "gamestate_integration_divoom_monitor.cfg";

pub const INSTALL_SPEC: GameInstallSpec = GameInstallSpec {
    game_dir: "dota 2 beta",
    marker_rel: &["game", "dota"],
    config_rel: &["game", "dota", "cfg", "gamestate_integration", CONFIG_FILE_NAME],
    port: GSI_PORT,
    config_body: gsi_config,
};

/// Map states in which the player's hero is on screen.
const PLAYING_STATES: &[&str] = &[
    "DOTA_GAMERULES_STATE_STRATEGY_TIME",
    "DOTA_GAMERULES_STATE_TEAM_SHOWCASE",
    "DOTA_GAMERULES_STATE_WAIT_FOR_MAP_TO_LOAD",
    "DOTA_GAMERULES_STATE_PRE_GAME",
    "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS",
];

/// Keys of the `{dota_*}` placeholders. Must match DOTA2_VALUES in src/constants.ts.
pub const VALUE_KEYS: &[&str] = &[
    "dota_hero",
    "dota_level",
    "dota_state",
    "dota_hp",
    "dota_max_hp",
    "dota_hp_bar",
    "dota_mana",
    "dota_max_mana",
    "dota_mana_bar",
    "dota_gold",
    "dota_gpm",
    "dota_xpm",
    "dota_buyback",
    "dota_kills",
    "dota_deaths",
    "dota_assists",
    "dota_lh",
    "dota_dn",
    "dota_streak",
    "dota_radiant",
    "dota_dire",
    "dota_clock",
    "dota_daytime",
];

/// What the screens show; fields keep their snake_case names on the JS side
/// (src/types/games.ts).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Dota2Game {
    /// A match with the player's hero is on (hero picked, not finished).
    pub active: bool,
    /// `DOTA_GAMERULES_STATE_*`, if the game is on a map.
    pub game_state: Option<String>,
    /// Internal name, e.g. `npc_dota_hero_antimage`; empty before the pick.
    pub hero: String,
    /// "radiant" or "dire".
    pub team: Option<String>,
    pub level: u32,
    pub alive: bool,
    pub respawn_seconds: u32,
    pub health: u32,
    pub max_health: u32,
    pub mana: u32,
    pub max_mana: u32,
    pub gold: u32,
    pub gpm: u32,
    pub xpm: u32,
    pub buyback_cost: u32,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub last_hits: u32,
    pub denies: u32,
    pub kill_streak: u32,
    pub radiant_score: u32,
    pub dire_score: u32,
    /// Seconds, negative before the horn.
    pub clock_time: i64,
    pub daytime: bool,
    /// Internal item names (`item_blink`) of slots 0–5; `None` for an empty slot.
    pub items: Vec<Option<String>>,
    /// Slots 6–8.
    pub backpack: Vec<Option<String>>,
    pub neutral: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Dota2Status {
    /// The GSI server is listening on `port`.
    pub listening: bool,
    pub port: u16,
    /// Why the server isn't listening (e.g. port taken).
    pub error: Option<String>,
    /// Dota sent something recently (it is running with the config installed).
    pub connected: bool,
    pub game: Dota2Game,
    /// Current text of every `{dota_*}` placeholder, as the device shows it.
    pub values: BTreeMap<String, String>,
}

static STORE: GsiStore<Dota2Game> = GsiStore::new();

pub fn status() -> Dota2Status {
    let game = STORE.current_game();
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
    Dota2Status {
        listening,
        port: GSI_PORT,
        error,
        connected,
        game,
        values,
    }
}

pub async fn start_gsi_server() {
    STORE.start_server(GSI_PORT, parse_with_ctx).await;
}

fn parse_with_ctx(payload: &Value, _prev: Option<&Dota2Game>, _now: Instant) -> Dota2Game {
    parse_payload(payload)
}

// ---------------------------------------------------------------------------
// Placeholders
// ---------------------------------------------------------------------------

/// For gsi.rs / live_screen.rs: `None` if `key` is not a Dota placeholder,
/// `Some(None)` when there is no game data.
pub fn placeholder_value(key: &str) -> Option<Option<String>> {
    if !VALUE_KEYS.contains(&key) {
        return None;
    }
    match STORE.current_game() {
        Some(game) => game_value(key, &game),
        None => Some(None),
    }
}

fn game_value(key: &str, g: &Dota2Game) -> Option<Option<String>> {
    let n = |v: u32| Some(v.to_string());
    Some(match key {
        "dota_hero" => (!g.hero.is_empty()).then(|| hero_display_name(&g.hero)),
        "dota_level" => n(g.level),
        "dota_state" => Some(if g.alive || g.hero.is_empty() {
            format!("Level {}", g.level)
        } else {
            format!("Dead {}s", g.respawn_seconds)
        }),
        "dota_hp" => n(g.health),
        "dota_max_hp" => n(g.max_health),
        "dota_hp_bar" => Some(gsi::progress_bar(g.health, g.max_health, BAR_SEGMENTS)),
        "dota_mana" => n(g.mana),
        "dota_max_mana" => n(g.max_mana),
        "dota_mana_bar" => Some(gsi::progress_bar(g.mana, g.max_mana, BAR_SEGMENTS)),
        "dota_gold" => n(g.gold),
        "dota_gpm" => n(g.gpm),
        "dota_xpm" => n(g.xpm),
        "dota_buyback" => n(g.buyback_cost),
        "dota_kills" => n(g.kills),
        "dota_deaths" => n(g.deaths),
        "dota_assists" => n(g.assists),
        "dota_lh" => n(g.last_hits),
        "dota_dn" => n(g.denies),
        "dota_streak" => n(g.kill_streak),
        "dota_radiant" => n(g.radiant_score),
        "dota_dire" => n(g.dire_score),
        "dota_clock" => Some(gsi::format_clock(g.clock_time)),
        "dota_daytime" => Some(if g.daytime { "Day" } else { "Night" }.to_string()),
        _ => return None,
    })
}

/// `npc_dota_hero_antimage` → `Anti-Mage`. Internal names that differ from
/// the shown ones are listed; the rest are title-cased.
pub fn hero_display_name(internal: &str) -> String {
    let short = internal.trim_start_matches("npc_dota_hero_");
    let known = match short {
        "antimage" => "Anti-Mage",
        "abyssal_underlord" => "Underlord",
        "centaur" => "Centaur Warrunner",
        "doom_bringer" => "Doom",
        "furion" => "Nature's Prophet",
        "life_stealer" => "Lifestealer",
        "magnataur" => "Magnus",
        "necrolyte" => "Necrophos",
        "nevermore" => "Shadow Fiend",
        "obsidian_destroyer" => "Outworld Destroyer",
        "queenofpain" => "Queen of Pain",
        "rattletrap" => "Clockwerk",
        "shredder" => "Timbersaw",
        "skeleton_king" => "Wraith King",
        "treant" => "Treant Protector",
        "vengefulspirit" => "Vengeful Spirit",
        "windrunner" => "Windranger",
        "wisp" => "Io",
        "zuus" => "Zeus",
        "keeper_of_the_light" => "Keeper of the Light",
        "skywrath_mage" => "Skywrath Mage",
        "drow_ranger" => "Drow Ranger",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    short
        .split('_')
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

fn parse_payload(payload: &Value) -> Dota2Game {
    let map = &payload["map"];
    let player = &payload["player"];
    let hero = &payload["hero"];
    let items = &payload["items"];

    let num = |v: &Value| v.as_u64().map(|n| n.min(u32::MAX as u64) as u32).unwrap_or(0);
    let item = |slot: &str| {
        items[slot]["name"]
            .as_str()
            .filter(|name| !name.is_empty() && *name != "empty")
            .map(str::to_string)
    };

    let game_state = map["game_state"].as_str().map(str::to_string);
    let hero_name = hero["name"]
        .as_str()
        .filter(|n| n.starts_with("npc_dota_hero_"))
        .unwrap_or("")
        .to_string();
    let active = !hero_name.is_empty()
        && game_state.as_deref().is_some_and(|s| PLAYING_STATES.contains(&s));

    Dota2Game {
        active,
        game_state,
        hero: hero_name,
        team: player["team_name"].as_str().map(str::to_string),
        level: num(&hero["level"]),
        alive: hero["alive"].as_bool().unwrap_or(true),
        respawn_seconds: num(&hero["respawn_seconds"]),
        health: num(&hero["health"]),
        max_health: num(&hero["max_health"]),
        mana: num(&hero["mana"]),
        max_mana: num(&hero["max_mana"]),
        gold: num(&player["gold"]),
        gpm: num(&player["gpm"]),
        xpm: num(&player["xpm"]),
        buyback_cost: num(&hero["buyback_cost"]),
        kills: num(&player["kills"]),
        deaths: num(&player["deaths"]),
        assists: num(&player["assists"]),
        last_hits: num(&player["last_hits"]),
        denies: num(&player["denies"]),
        kill_streak: num(&player["kill_streak"]),
        radiant_score: num(&map["radiant_score"]),
        dire_score: num(&map["dire_score"]),
        clock_time: map["clock_time"].as_i64().unwrap_or(0),
        daytime: map["daytime"].as_bool().unwrap_or(true),
        items: (0..6).map(|i| item(&format!("slot{}", i))).collect(),
        backpack: (6..9).map(|i| item(&format!("slot{}", i))).collect(),
        neutral: item("neutral0"),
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
        "provider"  "1"
        "map"       "1"
        "player"    "1"
        "hero"      "1"
        "items"     "1"
    }}
}}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;
    use tokio::net::TcpListener;

    fn playing_payload() -> Value {
        json!({
            "provider": { "name": "Dota 2", "appid": 570 },
            "map": {
                "game_state": "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS",
                "clock_time": 754, "daytime": false,
                "radiant_score": 12, "dire_score": 9
            },
            "player": {
                "team_name": "radiant", "gold": 1820, "gpm": 512, "xpm": 640,
                "kills": 7, "deaths": 2, "assists": 11, "last_hits": 143,
                "denies": 12, "kill_streak": 3
            },
            "hero": {
                "name": "npc_dota_hero_nevermore", "level": 14, "alive": false,
                "respawn_seconds": 23, "buyback_cost": 1105,
                "health": 0, "max_health": 1650, "mana": 400, "max_mana": 900
            },
            "items": {
                "slot0": { "name": "item_power_treads" },
                "slot1": { "name": "empty" },
                "slot2": { "name": "item_black_king_bar" },
                "slot6": { "name": "item_ward_observer" },
                "neutral0": { "name": "item_mysterious_hat" }
            },
            "previously": { "player": { "gold": 1700 } }
        })
    }

    #[test]
    fn parses_a_match_in_progress() {
        let g = parse_payload(&playing_payload());
        assert!(g.active);
        assert_eq!(g.hero, "npc_dota_hero_nevermore");
        assert_eq!(g.team.as_deref(), Some("radiant"));
        assert_eq!((g.kills, g.deaths, g.assists), (7, 2, 11));
        assert_eq!((g.gold, g.gpm, g.buyback_cost), (1820, 512, 1105));
        assert_eq!((g.radiant_score, g.dire_score), (12, 9));
        assert_eq!(
            g.items,
            vec![
                Some("item_power_treads".into()),
                None,
                Some("item_black_king_bar".into()),
                None,
                None,
                None
            ]
        );
        assert_eq!(g.backpack, vec![Some("item_ward_observer".into()), None, None]);
        assert_eq!(g.neutral.as_deref(), Some("item_mysterious_hat"));
    }

    #[test]
    fn menu_hero_pick_and_post_game_are_not_active() {
        assert!(!parse_payload(&json!({ "provider": { "appid": 570 } })).active);

        let mut picking = playing_payload();
        picking["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_HERO_SELECTION");
        picking["hero"] = json!({ "id": -1 });
        assert!(!parse_payload(&picking).active);

        let mut finished = playing_payload();
        finished["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_POST_GAME");
        assert!(!parse_payload(&finished).active);

        let mut strategy = playing_payload();
        strategy["map"]["game_state"] = json!("DOTA_GAMERULES_STATE_STRATEGY_TIME");
        assert!(parse_payload(&strategy).active);
    }

    #[test]
    fn formats_values() {
        let g = parse_payload(&playing_payload());
        let v = |key| game_value(key, &g).flatten().unwrap();
        assert_eq!(v("dota_hero"), "Shadow Fiend");
        assert_eq!(v("dota_state"), "Dead 23s");
        assert_eq!(v("dota_clock"), "12:34");
        assert_eq!(v("dota_daytime"), "Night");
        assert_eq!(v("dota_gold"), "1820");
        assert_eq!(gsi::format_clock(-75), "-1:15");
        assert_eq!(gsi::format_clock(5), "0:05");
        assert!(game_value("cpu", &g).is_none());
        assert!(VALUE_KEYS.iter().all(|k| game_value(k, &g).is_some()));
    }

    #[test]
    fn hero_names() {
        assert_eq!(hero_display_name("npc_dota_hero_antimage"), "Anti-Mage");
        assert_eq!(hero_display_name("npc_dota_hero_crystal_maiden"), "Crystal Maiden");
        assert_eq!(hero_display_name("npc_dota_hero_zuus"), "Zeus");
    }

    #[test]
    fn config_points_at_the_server() {
        let cfg = gsi_config(GSI_PORT);
        assert!(cfg.contains("\"uri\"           \"http://127.0.0.1:47631/\""));
        assert!(cfg.contains("\"items\"     \"1\""));
    }

    #[tokio::test]
    async fn server_keeps_the_posted_state() {
        // Any free port: the app may be running and holding GSI_PORT.
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tauri::async_runtime::spawn(STORE.serve(listener, parse_with_ctx));
        let body = playing_payload().to_string();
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
        assert!(sent, "GSI server did not answer");
        let st = status();
        assert!(st.connected && st.game.active);
        assert_eq!(st.values["dota_kills"], "7");
        assert_eq!(placeholder_value("dota_radiant"), Some(Some("12".into())));
    }
}
