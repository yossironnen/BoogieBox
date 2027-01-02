//! Defines Rust server support logic for Settings.

use std::collections::HashMap;

// ── Allowed setting keys ──────────────────────────────────────────────────────

/// Documents the ALLOWED GLOBAL SETTINGS KEYS public API surface.
pub const ALLOWED_GLOBAL_SETTINGS_KEYS: &[&str] = &[
    // Provider credentials
    "discogsToken",
    "spotifyClientId",
    "spotifyClientSecret",
    // DLNA
    "dlnaEnabled",
    "dlnaFriendlyName",
    "dlnaPort",
    "dlnaMediaMode",
    // Play On (UPnP renderer playback)
    "remotePlaybackEnabled",
    "remoteInterfaceIp",
    "remotePollMs",
    "remoteReleaseStopsRenderer",
    "guestJukeboxEnabled",
    // Subsonic API (`/rest`)
    "subsonicApiEnabled",
    "subsonicMaxTranscodes",
    "subsonicIgnoredArticles",
    "subsonicJukeboxRenderer",
    // BoogieMix
    "boogiemixCrossfadeDuration",
    "boogiemixDefaultStyle",
    "boogiemixGeminiApiKey",
    "boogiemixOpenRouterApiKey",
    "boogiemixOutputFolder",
    "boogiemixDeepAnalysisEnabled",
    "boogiemixDeepAnalysisPreferGpu",
    "boogiemixDeepAnalysisMaxConcurrent",
    "boogiemixDeepAnalysisTimeoutMs",
    "boogiemixDeepAnalysisCleanupTemp",
    "boogiemixDeepAnalysisTempDir",
    "boogiemixDeepAnalysisBackgroundMode",
    "boogiemixDeepAnalysisPauseBackground",
    "boogiemixDeepAnalysisModel",
    "boogiemixHighQualityWaitMs",
    "boogiemixBpmWaitMs",
    "boogiemixWaveformWaitMs",
    "boogiemixDebugCandidates",
    // Audio / playback
    "crossfadeMode",
    "crossfadeDuration",
    "crossfadeBeatMatch",
    "transcodeQuality",
    "replayGainEnabled",
    "vinylMode",
    // Loudness levelling (wip/loudness-levelling-plan.md)
    "loudnessAnalysisEnabled",
    "loudnessPlayOnMode",
    "loudnessSubsonicTranscodeMode",
    // Waveform
    "waveformGenerateOnMissing",
    "waveformBackgroundEnabled",
    "waveformBackgroundFrequencyHours",
    "waveformBackgroundBatchSize",
    "waveformBackgroundLastRun",
    "waveformBackgroundNextRun",
    // BPM
    "bpmAnalysisEnabled",
    "bpmBackgroundEnabled",
    "bpmBackgroundFrequencyHours",
    "bpmBackgroundLastRun",
    "bpmBackgroundNextRun",
    // Metadata provider order (ADR-0016)
    "metadataProviderOrder",
    // Artist Radio metadata
    "radioTrackTagSync",
    "radioKeylessProviders",
    // Update notice (update_check.rs)
    "updateCheckEnabled",
    "updateSkippedVersion",
    // Debug
    "scanDebugLoggingEnabled",
    "deepmixDebugLoggingEnabled",
];

/// Documents the ALLOWED USER SETTING KEYS public API surface.
pub const ALLOWED_USER_SETTING_KEYS: &[&str] = &[
    "theme",
    "adaptiveAccent",
    "uiThemeMode",
    "uiVintageStyle",
    "eqProfiles",
    "autoEqEnabled",
    "eqSelectedProfile",
    "eqGains",
    "eqMode",
    "parametricEqProfiles",
    "parametricEqSelectedProfile",
    "parametricEqBands",
    "userSavedEqEnabled",
    "volume",
    "muted",
    "hideCompilationOnlyArtists",
    "vinylHardcore",
    "vinylNeedleDrop",
    "vinylAnalogFxDisabled",
    "vinylNeedleDropIntensity",
    "loudnessMode",
    "loudnessPreampDb",
];

/// Levelling modes for the web player and Play On: off, track gain, album gain, or album gain when
/// the neighbouring queue items share the album.
pub const LOUDNESS_MODES: &[&str] = &["off", "track", "album", "auto"];
/// Levelling modes for Subsonic transcodes (no queue to look at, so no `auto`).
pub const LOUDNESS_TRANSCODE_MODES: &[&str] = &["off", "track", "album"];
/// Pre-amp range in dB, in 0.5 dB steps.
pub const LOUDNESS_PREAMP_RANGE: std::ops::RangeInclusive<f64> = -6.0..=6.0;

/// Theme modes accepted for the `uiThemeMode` user setting.
pub const UI_THEME_MODES: &[&str] = &["light", "dark", "dark-classic", "custom", "vintage"];

/// Vintage theme styles accepted for the `uiVintageStyle` user setting.
/// Mirrors `VintageStyle` in `client/src/vintageThemes.ts`.
pub const UI_VINTAGE_STYLES: &[&str] = &["recordshop", "hificonsole"];

/// Documents the USER SETTING MAX VALUE LEN public API surface.
pub const USER_SETTING_MAX_VALUE_LEN: usize = 4096;

/// Validates user-setting values that have a constrained production contract.
pub fn validate_user_setting_value(key: &str, value: &str) -> Result<(), String> {
    if key == "uiThemeMode" && !UI_THEME_MODES.contains(&value) {
        return Err(format!(
            "Setting 'uiThemeMode' must be one of: {}",
            UI_THEME_MODES.join(", ")
        ));
    }
    if key == "uiVintageStyle" && !UI_VINTAGE_STYLES.contains(&value) {
        return Err(format!(
            "Setting 'uiVintageStyle' must be one of: {}",
            UI_VINTAGE_STYLES.join(", ")
        ));
    }
    if key == "hideCompilationOnlyArtists" && value != "true" && value != "false" {
        return Err("Setting 'hideCompilationOnlyArtists' must be 'true' or 'false'".to_string());
    }
    if [
        "vinylHardcore",
        "vinylNeedleDrop",
        "vinylAnalogFxDisabled",
        "userSavedEqEnabled",
    ]
    .contains(&key)
        && value != "true"
        && value != "false"
    {
        return Err(format!("Setting '{key}' must be 'true' or 'false'"));
    }
    if key == "loudnessMode" && !LOUDNESS_MODES.contains(&value) {
        return Err(
            "Setting 'loudnessMode' must be 'off', 'track', 'album', or 'auto'".to_string(),
        );
    }
    if key == "loudnessPreampDb" {
        let n: f64 = value
            .trim()
            .parse()
            .map_err(|_| "Setting 'loudnessPreampDb' must be a number".to_string())?;
        if !LOUDNESS_PREAMP_RANGE.contains(&n) || (n * 2.0).fract() != 0.0 {
            return Err(
                "Setting 'loudnessPreampDb' must be between -6 and 6 in steps of 0.5".to_string(),
            );
        }
    }
    if key == "vinylNeedleDropIntensity" {
        let n: f64 = value
            .trim()
            .parse()
            .map_err(|_| "Setting 'vinylNeedleDropIntensity' must be a number".to_string())?;
        if !(0.0..=1.0).contains(&n) {
            return Err("Setting 'vinylNeedleDropIntensity' must be between 0 and 1".to_string());
        }
    }
    Ok(())
}

/// Documents the PLAYBACK SETTINGS KEYS public API surface.
pub const PLAYBACK_SETTINGS_KEYS: &[&str] = &[
    "transcodeQuality",
    "replayGainEnabled",
    "vinylMode",
    "loudnessPlayOnMode",
];

// ── Settings validation / normalization ───────────────────────────────────────

/// Validates and normalizes a map of global settings entries.
/// Returns `Err(reason)` for the first invalid key or value.
/// Documents the Normalize Settings Payload public API surface.
pub fn normalize_settings_payload(
    input: &HashMap<String, String>,
) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::with_capacity(input.len());
    for (key, value) in input {
        if !ALLOWED_GLOBAL_SETTINGS_KEYS.contains(&key.as_str()) {
            return Err(format!("Unknown setting key: {key}"));
        }
        let normalized = normalize_setting_value(key, value)?;
        out.insert(key.clone(), normalized);
    }
    Ok(out)
}

fn normalize_setting_value(key: &str, value: &str) -> Result<String, String> {
    match key {
        // Boolean flags
        "dlnaEnabled"
        | "remotePlaybackEnabled"
        | "remoteReleaseStopsRenderer"
        | "guestJukeboxEnabled"
        | "subsonicApiEnabled"
        | "waveformGenerateOnMissing"
        | "waveformBackgroundEnabled"
        | "bpmAnalysisEnabled"
        | "bpmBackgroundEnabled"
        | "radioKeylessProviders"
        | "scanDebugLoggingEnabled"
        | "updateCheckEnabled"
        | "deepmixDebugLoggingEnabled"
        | "replayGainEnabled"
        | "loudnessAnalysisEnabled"
        | "crossfadeBeatMatch"
        | "boogiemixDeepAnalysisEnabled"
        | "boogiemixDeepAnalysisPreferGpu"
        | "boogiemixDeepAnalysisCleanupTemp"
        | "boogiemixDeepAnalysisPauseBackground"
        | "boogiemixDebugCandidates" => {
            if value != "true" && value != "false" {
                return Err(format!("Setting '{key}' must be 'true' or 'false'"));
            }
            Ok(value.to_string())
        }

        // The release the update notice was silenced for: `x.y.z`, or empty to clear.
        // The admin's metadata provider order: validated and completed (provider_order).
        "metadataProviderOrder" => crate::provider_order::normalize_order_setting(value),

        "updateSkippedVersion" => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Ok(String::new());
            }
            match crate::update_check::parse_version(trimmed) {
                Some((major, minor, patch)) => Ok(format!("{major}.{minor}.{patch}")),
                None => Err(format!("Setting '{key}' must be a version like 1.2.3")),
            }
        }

        "loudnessPlayOnMode" => {
            if !LOUDNESS_MODES.contains(&value) {
                return Err(format!(
                    "Setting '{key}' must be 'off', 'track', 'album', or 'auto'"
                ));
            }
            Ok(value.to_string())
        }
        "loudnessSubsonicTranscodeMode" => {
            if !LOUDNESS_TRANSCODE_MODES.contains(&value) {
                return Err(format!(
                    "Setting '{key}' must be 'off', 'track', or 'album'"
                ));
            }
            Ok(value.to_string())
        }

        // Artist Radio track-tag sync: off, radio-launch only, or full-library backfill.
        "radioTrackTagSync" => {
            if !["off", "lazy", "full"].contains(&value) {
                return Err(format!("Setting '{key}' must be 'off', 'lazy', or 'full'"));
            }
            Ok(value.to_string())
        }

        "boogiemixDeepAnalysisModel" => {
            if !["mdx_extra_q", "htdemucs", "hpss"].contains(&value) {
                return Err(format!(
                    "Setting '{key}' must be 'mdx_extra_q', 'htdemucs', or 'hpss'"
                ));
            }
            Ok(value.to_string())
        }

        "boogiemixDeepAnalysisBackgroundMode" => {
            if ![
                "off",
                "playlists_only",
                "favorites_and_playlists",
                "all_music",
            ]
            .contains(&value)
            {
                return Err(format!("Setting '{key}' has an invalid value"));
            }
            Ok(value.to_string())
        }

        // dlnaPort: integer 1024–65535
        "dlnaPort" => {
            let n: u32 = value
                .trim()
                .parse()
                .map_err(|_| format!("Setting '{key}' must be an integer"))?;
            if !(1024..=65535).contains(&n) {
                return Err(format!("Setting '{key}' must be between 1024 and 65535"));
            }
            Ok(n.to_string())
        }

        // Play On poll interval while playing: 500–5000 ms
        "remotePollMs" => {
            let n: u32 = value
                .trim()
                .parse()
                .map_err(|_| format!("Setting '{key}' must be an integer"))?;
            if !(500..=5000).contains(&n) {
                return Err(format!("Setting '{key}' must be between 500 and 5000"));
            }
            Ok(n.to_string())
        }

        // Concurrent Subsonic transcodes: 1–8
        "subsonicMaxTranscodes" => {
            let n: u32 = value
                .trim()
                .parse()
                .map_err(|_| format!("Setting '{key}' must be an integer"))?;
            if !(1..=8).contains(&n) {
                return Err(format!("Setting '{key}' must be between 1 and 8"));
            }
            Ok(n.to_string())
        }

        // Articles ignored when indexing artists: up to 20 words of letters/apostrophes
        "subsonicIgnoredArticles" => {
            let words: Vec<&str> = value.split_whitespace().collect();
            if words.len() > 20
                || words.iter().any(|w| {
                    w.chars().count() > 20 || !w.chars().all(|c| c.is_alphabetic() || c == '\'')
                })
            {
                return Err(format!(
                    "Setting '{key}' must be up to 20 words made of letters"
                ));
            }
            Ok(words.join(" "))
        }

        // Subsonic jukebox: empty (off) or a Play On renderer UDN
        "subsonicJukeboxRenderer" => {
            let v = value.trim();
            if v.is_empty() || crate::routes::remote_routes::valid_udn(v) {
                Ok(v.to_string())
            } else {
                Err(format!("Setting '{key}' must be empty or a renderer id"))
            }
        }

        // Play On interface override: empty (auto) or a private/link-local IPv4 address
        "remoteInterfaceIp" => {
            let v = value.trim();
            if v.is_empty() {
                return Ok(String::new());
            }
            match v.parse::<std::net::Ipv4Addr>() {
                Ok(ip) if ip.is_private() || ip.is_link_local() => Ok(ip.to_string()),
                _ => Err(format!(
                    "Setting '{key}' must be empty or a private IPv4 address"
                )),
            }
        }

        // dlnaMediaMode: enum
        "dlnaMediaMode" => {
            if value != "audio" {
                return Err(format!("Setting '{key}' must be 'audio'"));
            }
            Ok(value.to_string())
        }

        // transcodeQuality: enum
        "transcodeQuality" => {
            if !["low", "medium", "high"].contains(&value) {
                return Err(format!(
                    "Setting '{key}' must be 'low', 'medium', or 'high'"
                ));
            }
            Ok(value.to_string())
        }

        // vinylMode: enum
        "vinylMode" => {
            if !["standard", "vinyl"].contains(&value) {
                return Err(format!("Setting '{key}' must be 'standard' or 'vinyl'"));
            }
            Ok(value.to_string())
        }

        // crossfadeMode: known modes
        "crossfadeMode" => {
            if !["off", "crossfade", "zerogap"].contains(&value) {
                return Err(format!(
                    "Setting '{key}' must be 'off', 'crossfade', or 'zerogap'"
                ));
            }
            Ok(value.to_string())
        }

        // Numeric float range for hours: 0.5–720
        "waveformBackgroundFrequencyHours" | "bpmBackgroundFrequencyHours" => {
            let n: f64 = value
                .trim()
                .parse()
                .map_err(|_| format!("Setting '{key}' must be a number"))?;
            if !(0.5..=720.0).contains(&n) {
                return Err(format!("Setting '{key}' must be between 0.5 and 720"));
            }
            Ok(n.to_string())
        }

        // BoogieMix analysis wait budgets: 0–60000 ms (server caps at 60s regardless)
        "boogiemixHighQualityWaitMs" | "boogiemixBpmWaitMs" | "boogiemixWaveformWaitMs" => {
            let n: u32 = value
                .trim()
                .parse()
                .map_err(|_| format!("Setting '{key}' must be an integer"))?;
            if n > 60_000 {
                return Err(format!("Setting '{key}' must be between 0 and 60000"));
            }
            Ok(n.to_string())
        }

        // Waveform batch size: 1–5000
        "waveformBackgroundBatchSize" => {
            let n: u32 = value
                .trim()
                .parse()
                .map_err(|_| format!("Setting '{key}' must be an integer"))?;
            if !(1..=5000).contains(&n) {
                return Err(format!("Setting '{key}' must be between 1 and 5000"));
            }
            Ok(n.to_string())
        }

        // defaultVideoQuality: enum
        "defaultVideoQuality" => {
            if !["original", "high", "medium", "low"].contains(&value) {
                return Err(format!(
                    "Setting '{key}' must be 'original', 'high', 'medium', or 'low'"
                ));
            }
            Ok(value.to_string())
        }

        // hardwareAccelerationMode: enum
        "hardwareAccelerationMode" => {
            if !["off", "auto", "nvenc", "qsv", "amf"].contains(&value) {
                return Err(format!("Setting '{key}' has an invalid value"));
            }
            Ok(value.to_string())
        }

        // defaultSubtitleMode: enum
        "defaultSubtitleMode" => {
            if !["off", "forced", "on"].contains(&value) {
                return Err(format!("Setting '{key}' must be 'off', 'forced', or 'on'"));
            }
            Ok(value.to_string())
        }

        // Anything else accepted as-is (strings, paths, API keys, timestamps)
        _ => Ok(value.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unknown_key() {
        let mut map = HashMap::new();
        map.insert("unknownKey".into(), "value".into());
        assert!(normalize_settings_payload(&map).is_err());
    }

    #[test]
    fn rejects_invalid_boolean() {
        let mut map = HashMap::new();
        map.insert("dlnaEnabled".into(), "yes".into());
        assert!(normalize_settings_payload(&map).is_err());
    }

    #[test]
    fn accepts_valid_boolean() {
        let mut map = HashMap::new();
        map.insert("dlnaEnabled".into(), "true".into());
        assert!(normalize_settings_payload(&map).is_ok());
    }

    #[test]
    fn update_check_switch_takes_true_or_false_and_its_cache_keys_are_not_writable() {
        let check = |key: &str, value: &str| {
            let mut map = HashMap::new();
            map.insert(key.to_string(), value.to_string());
            normalize_settings_payload(&map)
        };
        assert!(check("updateCheckEnabled", "false").is_ok());
        assert!(check("updateCheckEnabled", "off").is_err());
        assert!(check("updateCheckLatest", "{}").is_err());
        assert!(check("updateCheckLastRun", "0").is_err());
        assert_eq!(
            check("updateSkippedVersion", "v0.9.140").unwrap()["updateSkippedVersion"],
            "0.9.140"
        );
        assert_eq!(
            check("updateSkippedVersion", "").unwrap()["updateSkippedVersion"],
            ""
        );
        assert!(check("updateSkippedVersion", "soon").is_err());
    }

    #[test]
    fn rejects_invalid_dlna_port() {
        let mut map = HashMap::new();
        map.insert("dlnaPort".into(), "80".into());
        assert!(normalize_settings_payload(&map).is_err());
    }

    #[test]
    fn validates_subsonic_settings() {
        let check = |key: &str, value: &str| {
            let mut map = HashMap::new();
            map.insert(key.to_string(), value.to_string());
            normalize_settings_payload(&map).map(|m| m[key].clone())
        };
        assert_eq!(check("subsonicApiEnabled", "true").unwrap(), "true");
        assert!(check("subsonicApiEnabled", "on").is_err());
        assert_eq!(check("subsonicMaxTranscodes", " 4 ").unwrap(), "4");
        assert!(check("subsonicMaxTranscodes", "0").is_err());
        assert!(check("subsonicMaxTranscodes", "9").is_err());
        assert_eq!(
            check("subsonicIgnoredArticles", "  The   El  L'  ").unwrap(),
            "The El L'"
        );
        assert_eq!(check("subsonicIgnoredArticles", "").unwrap(), "");
        assert!(check("subsonicIgnoredArticles", "The <script>").is_err());
        assert!(check("subsonicIgnoredArticles", &"a ".repeat(21)).is_err());
        assert_eq!(check("subsonicJukeboxRenderer", " ").unwrap(), "");
        assert_eq!(
            check(
                "subsonicJukeboxRenderer",
                "uuid:4d696e69-444c-164e-9d41-ecf4bbc0b4f2"
            )
            .unwrap(),
            "uuid:4d696e69-444c-164e-9d41-ecf4bbc0b4f2"
        );
        assert!(check("subsonicJukeboxRenderer", "<script>").is_err());
    }

    #[test]
    fn validates_play_on_settings() {
        let check = |key: &str, value: &str| {
            let mut map = HashMap::new();
            map.insert(key.to_string(), value.to_string());
            normalize_settings_payload(&map).map(|m| m[key].clone())
        };
        assert_eq!(check("remotePlaybackEnabled", "false").unwrap(), "false");
        assert!(check("remoteReleaseStopsRenderer", "yes").is_err());
        assert_eq!(check("remotePollMs", " 1000 ").unwrap(), "1000");
        assert!(check("remotePollMs", "499").is_err());
        assert!(check("remotePollMs", "5001").is_err());
        assert!(check("remotePollMs", "fast").is_err());
        assert_eq!(check("remoteInterfaceIp", "  ").unwrap(), "");
        assert_eq!(
            check("remoteInterfaceIp", "192.168.1.10").unwrap(),
            "192.168.1.10"
        );
        assert_eq!(
            check("remoteInterfaceIp", "169.254.0.2").unwrap(),
            "169.254.0.2"
        );
        assert!(check("remoteInterfaceIp", "8.8.8.8").is_err());
        assert!(check("remoteInterfaceIp", "fe80::1").is_err());
        assert!(check("remoteInterfaceIp", "router").is_err());
    }

    #[test]
    fn accepts_valid_transcode_quality() {
        let mut map = HashMap::new();
        map.insert("transcodeQuality".into(), "high".into());
        assert!(normalize_settings_payload(&map).is_ok());
    }

    #[test]
    fn accepts_valid_boogiemix_wait_ms_settings() {
        let mut map = HashMap::new();
        map.insert("boogiemixHighQualityWaitMs".into(), "20000".into());
        map.insert("boogiemixBpmWaitMs".into(), "15000".into());
        map.insert("boogiemixWaveformWaitMs".into(), "15000".into());
        assert!(normalize_settings_payload(&map).is_ok());
    }

    #[test]
    fn rejects_boogiemix_wait_ms_over_cap() {
        let mut map = HashMap::new();
        map.insert("boogiemixBpmWaitMs".into(), "60001".into());
        assert!(normalize_settings_payload(&map).is_err());
    }

    #[test]
    fn rejects_boogiemix_wait_ms_non_numeric() {
        let mut map = HashMap::new();
        map.insert("boogiemixWaveformWaitMs".into(), "abc".into());
        assert!(normalize_settings_payload(&map).is_err());
    }

    #[test]
    fn validates_artist_radio_settings() {
        for value in ["off", "lazy", "full"] {
            assert!(normalize_one("radioTrackTagSync", value).is_ok(), "{value}");
        }
        assert!(normalize_one("radioTrackTagSync", "always").is_err());
        assert!(normalize_one("radioKeylessProviders", "true").is_ok());
        assert!(normalize_one("radioKeylessProviders", "false").is_ok());
        assert!(normalize_one("radioKeylessProviders", "yes").is_err());
    }

    #[test]
    fn accepts_boogiemix_wait_ms_zero() {
        assert!(normalize_one("boogiemixHighQualityWaitMs", "0").is_ok());
    }

    #[test]
    fn validates_hybrid_theme_modes() {
        assert!(validate_user_setting_value("uiThemeMode", "light").is_ok());
        assert!(validate_user_setting_value("uiThemeMode", "dark").is_ok());
        assert!(validate_user_setting_value("uiThemeMode", "dark-classic").is_ok());
        assert!(validate_user_setting_value("uiThemeMode", "custom").is_ok());
        assert!(validate_user_setting_value("uiThemeMode", "vintage").is_ok());
        assert!(validate_user_setting_value("uiThemeMode", "neon").is_err());
    }

    #[test]
    fn the_saved_eq_switch_is_a_user_setting_and_takes_true_or_false() {
        assert!(ALLOWED_USER_SETTING_KEYS.contains(&"userSavedEqEnabled"));
        assert!(validate_user_setting_value("userSavedEqEnabled", "true").is_ok());
        assert!(validate_user_setting_value("userSavedEqEnabled", "false").is_ok());
        assert!(validate_user_setting_value("userSavedEqEnabled", "on").is_err());
    }

    #[test]
    fn validates_vintage_styles() {
        assert!(ALLOWED_USER_SETTING_KEYS.contains(&"uiVintageStyle"));
        assert!(validate_user_setting_value("uiVintageStyle", "recordshop").is_ok());
        assert!(validate_user_setting_value("uiVintageStyle", "hificonsole").is_ok());
        assert!(validate_user_setting_value("uiVintageStyle", "walnut").is_err());
        assert!(validate_user_setting_value("uiVintageStyle", "").is_err());
    }

    fn normalize_one(key: &str, value: &str) -> Result<String, String> {
        let mut map = HashMap::new();
        map.insert(key.to_string(), value.to_string());
        normalize_settings_payload(&map).map(|out| out.get(key).cloned().unwrap())
    }

    #[test]
    fn validates_loudness_settings() {
        for mode in ["off", "track", "album", "auto"] {
            assert!(validate_user_setting_value("loudnessMode", mode).is_ok());
            assert_eq!(
                normalize_one("loudnessPlayOnMode", mode).as_deref(),
                Ok(mode)
            );
        }
        assert!(validate_user_setting_value("loudnessMode", "loud").is_err());
        for ok in ["-6", "0", "1.5", "6"] {
            assert!(
                validate_user_setting_value("loudnessPreampDb", ok).is_ok(),
                "{ok}"
            );
        }
        for bad in ["-6.5", "0.3", "x", "7"] {
            assert!(
                validate_user_setting_value("loudnessPreampDb", bad).is_err(),
                "{bad}"
            );
        }
        assert!(normalize_one("loudnessSubsonicTranscodeMode", "album").is_ok());
        assert!(normalize_one("loudnessSubsonicTranscodeMode", "auto").is_err());
        assert!(normalize_one("loudnessPlayOnMode", "loud").is_err());
        assert!(normalize_one("loudnessAnalysisEnabled", "false").is_ok());
        assert!(normalize_one("loudnessAnalysisEnabled", "no").is_err());
    }

    #[test]
    fn validates_boolean_style_user_settings() {
        assert!(validate_user_setting_value("hideCompilationOnlyArtists", "true").is_ok());
        assert!(validate_user_setting_value("hideCompilationOnlyArtists", "maybe").is_err());
        for key in ["vinylHardcore", "vinylNeedleDrop", "vinylAnalogFxDisabled"] {
            assert!(validate_user_setting_value(key, "true").is_ok());
            assert!(validate_user_setting_value(key, "false").is_ok());
            assert!(validate_user_setting_value(key, "sometimes").is_err());
        }
    }

    #[test]
    fn validates_vinyl_needle_drop_intensity_range() {
        assert!(validate_user_setting_value("vinylNeedleDropIntensity", "0.5").is_ok());
        assert!(validate_user_setting_value("vinylNeedleDropIntensity", "0").is_ok());
        assert!(validate_user_setting_value("vinylNeedleDropIntensity", "1").is_ok());
        assert!(validate_user_setting_value("vinylNeedleDropIntensity", "1.5").is_err());
        assert!(validate_user_setting_value("vinylNeedleDropIntensity", "-0.1").is_err());
        assert!(validate_user_setting_value("vinylNeedleDropIntensity", "not-a-number").is_err());
    }

    #[test]
    fn keys_with_no_extra_constraint_pass_through_unvalidated() {
        // volume/muted/theme/etc. carry no format restriction in
        // validate_user_setting_value — anything is accepted.
        assert!(validate_user_setting_value("volume", "loud").is_ok());
        assert!(validate_user_setting_value("theme", "anything").is_ok());
    }

    #[test]
    fn boogiemix_deep_analysis_model_and_background_mode_enums() {
        assert!(normalize_one("boogiemixDeepAnalysisModel", "mdx_extra_q").is_ok());
        assert!(normalize_one("boogiemixDeepAnalysisModel", "htdemucs").is_ok());
        assert!(normalize_one("boogiemixDeepAnalysisModel", "hpss").is_ok());
        assert!(normalize_one("boogiemixDeepAnalysisModel", "bogus").is_err());

        for mode in [
            "off",
            "playlists_only",
            "favorites_and_playlists",
            "all_music",
        ] {
            assert!(normalize_one("boogiemixDeepAnalysisBackgroundMode", mode).is_ok());
        }
        assert!(normalize_one("boogiemixDeepAnalysisBackgroundMode", "bogus").is_err());
    }

    #[test]
    fn dlna_media_mode_only_accepts_audio() {
        assert!(normalize_one("dlnaMediaMode", "audio").is_ok());
        assert!(normalize_one("dlnaMediaMode", "video").is_err());
    }

    #[test]
    fn vinyl_mode_and_crossfade_mode_enums() {
        assert!(normalize_one("vinylMode", "standard").is_ok());
        assert!(normalize_one("vinylMode", "vinyl").is_ok());
        assert!(normalize_one("vinylMode", "bogus").is_err());

        for mode in ["off", "crossfade", "zerogap"] {
            assert!(normalize_one("crossfadeMode", mode).is_ok());
        }
        assert!(normalize_one("crossfadeMode", "bogus").is_err());
        assert!(normalize_one("crossfadeBeatMatch", "true").is_ok());
        assert!(normalize_one("crossfadeBeatMatch", "maybe").is_err());
    }

    #[test]
    fn frequency_hours_and_batch_size_are_range_checked() {
        assert!(normalize_one("waveformBackgroundFrequencyHours", "24").is_ok());
        assert!(normalize_one("waveformBackgroundFrequencyHours", "0.5").is_ok());
        assert!(normalize_one("waveformBackgroundFrequencyHours", "0.1").is_err());
        assert!(normalize_one("waveformBackgroundFrequencyHours", "1000").is_err());
        assert!(normalize_one("waveformBackgroundFrequencyHours", "abc").is_err());

        assert!(normalize_one("bpmBackgroundFrequencyHours", "12").is_ok());
        assert!(normalize_one("bpmBackgroundFrequencyHours", "0").is_err());

        assert!(normalize_one("waveformBackgroundBatchSize", "100").is_ok());
        assert!(normalize_one("waveformBackgroundBatchSize", "0").is_err());
        assert!(normalize_one("waveformBackgroundBatchSize", "10000").is_err());
        assert!(normalize_one("waveformBackgroundBatchSize", "abc").is_err());
    }

    #[test]
    fn unrestricted_keys_pass_through_as_is() {
        // discogsToken/spotifyClientId/etc. hit the catch-all `_ => Ok(value)` arm.
        assert_eq!(
            normalize_one("discogsToken", "some-token-value").unwrap(),
            "some-token-value"
        );
    }

    #[test]
    fn normalize_settings_payload_handles_multiple_keys_atomically() {
        let mut map = HashMap::new();
        map.insert("dlnaEnabled".to_string(), "true".to_string());
        map.insert("transcodeQuality".to_string(), "medium".to_string());
        let result = normalize_settings_payload(&map).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result["dlnaEnabled"], "true");
        assert_eq!(result["transcodeQuality"], "medium");
    }
}
