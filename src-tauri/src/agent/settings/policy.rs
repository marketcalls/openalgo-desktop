//! The settings a run is built with, read fresh from `ag_setting` (the
//! web's `settings.is_trading_enabled`, `get_system_prompt_override` and
//! the voice and external data switches as `builder.py` reads them).

use super::schema::{MCP_ENABLED, TRADING_ENABLED, VOICE_AGENT_NAME, VOICE_TRADING_ENABLED};
use super::Snapshot;
use crate::agent::contract::policy::{RunPolicy, RunSettings};
use crate::agent::contract::tool::Surface;
use crate::agent::switches::Switch;
use crate::state::AppState;

/// The config lane's [`RunPolicy`], installed at startup.
pub struct SettingsPolicy;

impl RunPolicy for SettingsPolicy {
    fn settings(&self, app: &AppState, surface: Surface) -> RunSettings {
        let snapshot = Snapshot::read(app);
        let mut settings = run_settings(&snapshot);
        // A surface with no connector switched on gets neither the external
        // data tools nor their prompt section, whatever the switch says (the
        // web's `_effective_mcp_enabled`), and is not told of the switch.
        let connectors = !app.agent.mcp().for_surface(app, surface).is_empty();
        settings.mcp_enabled = settings.mcp_enabled && connectors;
        settings.has_connectors = connectors;
        settings.switches_off = switches_off(&snapshot, surface, connectors);
        settings
    }
}

/// The switches that keep an ability of a run on `surface` off (the web's
/// `switches.off_for`). `connectors`: the trader has one for it.
fn switches_off(s: &Snapshot, surface: Surface, connectors: bool) -> Vec<Switch> {
    let spoken = surface == Surface::Voice;
    [
        (Switch::Trading, !s.flag(TRADING_ENABLED)),
        (
            Switch::VoiceTrading,
            spoken && !s.flag(VOICE_TRADING_ENABLED),
        ),
        (Switch::Connectors, connectors && !s.flag(MCP_ENABLED)),
    ]
    .into_iter()
    .filter_map(|(switch, off)| off.then_some(switch))
    .collect()
}

/// A run's settings from one read. The spoken surface may trade only while
/// the master switch is on too (the web's `trading_effective`), so there is
/// one place that stops every order. `mcp_enabled` is the trader's switch
/// (that a connector is on for the surface is added by [`SettingsPolicy`],
/// with the switches that are off).
pub fn run_settings(s: &Snapshot) -> RunSettings {
    let trading = s.flag(TRADING_ENABLED);
    let name = s.text(VOICE_AGENT_NAME).trim();
    RunSettings {
        trading_enabled: trading,
        voice_trading_enabled: trading && s.flag(VOICE_TRADING_ENABLED),
        mcp_enabled: s.flag(MCP_ENABLED),
        has_connectors: false,
        switches_off: Vec::new(),
        system_prompt_override: s.system_prompt_override(),
        voice_agent_name: (!name.is_empty()).then(|| name.to_string()),
    }
}
