//! The Agent (`/agent`, the `/charts` Assistant panel): an LLM that
//! answers from OpenAlgo's own services, at parity with OpenAlgo web's
//! `services/agent` (its build contract is the web's
//! `docs/design/55-agent/README.md`; where the two disagree the web code is
//! right).
//!
//! What lives where:
//!
//! - `contract/`: the interfaces every part codes against: the stream
//!   frames, the tool trait and its context, the resolved model and its
//!   resolver, the viz side channel, the approval hook.
//! - `tools/`: the registry, one line per toolkit, and the in-process
//!   `/api/v1` path the tools reach OpenAlgo through.
//! - `indicators/`: the 128 `openalgo.ta` indicators the indicator tools
//!   compute, on `oa_core`, with the web's registry and refusals.
//! - `data/`: what a turn's tools read, kept by name, and the views
//!   `show_data` draws of it.
//! - `openui/`: what a view the model wrote may hold, read and checked
//!   before `render_ui` draws it; `views/`: the reads such a view makes, and
//!   what the trader picked in it.
//! - `prompts/`: the system prompt, its sections and the untrusted-text
//!   wrappers.
//! - `conversations/`: conversations, messages, the runs' own history and
//!   paused runs (migration `097_agent_core`).
//! - `bots/`: the trader's bots and the built-in one: what each answers with
//!   and may use, and its history (migration `127_agent_bots`); what it
//!   keeps of the chats: memory, learned skills, noticing and its journal.
//! - `attachments`: files on a turn, the vision check's input.
//! - `chart_catalogue`: the indicators the `/charts` chart can draw, from
//!   the generated `docs/prompt/indicators/chart-indicators.md`.
//! - `chart_contract`: the `/charts` chart wire contract both ways, the
//!   context the panel sends and the commands the chart tools send back;
//!   `chart_geometry`: levels, rails, zones and patterns from real bars.
//! - `tool_guard`: a call's arguments read, checked and coerced before the
//!   tool runs, and the correction the model reads when they do not fit.
//! - `redact`: secrets out of anything shown, stored or logged.
//! - `reordering`: the characters that cannot be seen, refused in what is
//!   saved and taken out of a question's card and of the trader's words.
//! - `words`: what a word of a message is to the two taint boundaries
//!   (web search and external data), and which words are the trader's.
//! - `chat/`: the chat service the routes call; `run/`: one turn, its loop
//!   and its stored state; `follow_ups/`: what the trader sends while a chat
//!   answers (migration `144_agent_follow_ups`); `long_chats/`: the summary
//!   a long chat goes on from, and the fresh start; `stream/`: a turn's
//!   frames as SSE; `reply`: a refusal before anything streams.
//! - `events`: what the pages update on instead of asking again and again.
//! - `unattended/`: the answers OpenAlgo starts itself, their waiting line
//!   and clock (migration `150_agent_unattended`); `check_backs/` and
//!   `watches/`: the times, prices and orders a bot comes back to its chat
//!   for (migrations `152_agent_check_backs`, `153_agent_watches`);
//!   `inbox/`: what waits on the trader (migration `151_agent_inbox`);
//!   `also_send/`: an answer on its way to the alert channels; `leaving`:
//!   text on its way out of OpenAlgo; `routines/`: the bots' automations
//!   (migrations `160_agent_routines`, `161_agent_routine_reports`,
//!   `162_agent_routine_calls`).
//! - `chat_apps/`: the trader's own accounts in Telegram, WhatsApp, Slack and
//!   Discord, paired to talk to the bots from there (migration
//!   `168_agent_chat_apps`).
//! - `voice/`: the spoken surface (the session mint, its settings and key,
//!   spoken approval, the spoken-line record).
//! - `mcp/`: the connectors the Agent reads over MCP (NSE India's and the
//!   trader's own) and the EXTERNAL DATA prompt section.
//! - `media/`: the images, videos and sound a connector made, kept with their
//!   chat (migration `136_agent_media`).
//! - `apps/`: the page a connector's tool comes with, in its frame in the chat
//!   (migration `177_agent_apps`).
//! - `skills/`: the authoring guidance the Agent reads on demand and the
//!   SKILLS prompt section.
//! - `engines/`: another company's AI program on this computer, started to
//!   answer a chat with OpenAlgo's own tools only.
//! - `settings/`, `providers/`, `catalog/`, `models/`, `resolver`, `plan`,
//!   `setup_gate`: the configuration (migration `098_agent_config`): the
//!   Agent's settings and run policy, the provider kinds and their genai
//!   targets, the model catalogue, the trader's models and keys, which model
//!   a run uses, the ChatGPT plan's sign-in seen from the registry, and the
//!   setup gate.
//! - `safety`: the order guard, the kill switch, the session counters,
//!   the audit trail and the approval hook.
//! - `transfer/`: every bot and what each learned as one file, and such a
//!   file imported (migration `157_agent_transfer`).
//! - `usage/`: what the answers used, by month and week, and the monthly
//!   spend limit (migration `118_agent_usage`).
//!
//! Nothing a turn needs starts at boot: a run is built when the trader sends
//! a message, so a platform whose Agent cannot work still starts. [`start`]
//! closes runs a quit left open and sweeps ended tapes once a minute, and
//! ends the turns of every browser session that ends, whatever ends it;
//! [`AgentModule::stop_all`] ends every turn at sign-out, lock, reset and
//! quit.

pub mod also_send;
pub mod apps;
pub mod attachments;
pub mod bots;
pub mod catalog;
pub mod chart_catalogue;
pub mod chart_contract;
pub mod chart_geometry;
pub mod chat;
pub mod chat_apps;
pub mod chatgpt;
pub mod check_backs;
pub mod contract;
pub mod conversations;
pub(crate) mod data;
pub mod documents;
pub mod engines;
pub mod events;
pub mod follow_ups;
pub mod inbox;
pub mod indicators;
pub(crate) mod leaving;
pub mod long_chats;
pub mod mcp;
pub mod media;
pub mod models;
pub mod openui;
pub mod outbound;
pub mod plan;
pub mod prompts;
pub mod providers;
pub mod quick_model;
pub mod redact;
pub mod reordering;
pub mod reply;
pub mod resolver;
pub mod routines;
pub mod run;
pub mod safety;
pub mod settings;
pub mod setup_gate;
pub mod skills;
pub mod stream;
pub mod switches;
#[cfg(test)]
pub(crate) mod testing;
pub mod tool_guard;
pub mod tools;
pub mod transfer;
pub mod unattended;
pub mod usage;
pub mod views;
pub mod voice;
pub mod watches;
pub mod websearch;
pub mod words;

use contract::approval::ApprovalHook;
use contract::model::{ModelResolver, NoModelConfigured};
use contract::policy::{DefaultPolicy, RunPolicy, SectionSource};
use contract::tool::ToolGroup;
use follow_ups::owners::Owners;
use long_chats::folds::Folds;
use parking_lot::{Mutex, RwLock};
use plan::{NoPlanSignIn, PlanSignIn};
use run::client::ModelClient;
use run::registry::LiveTurns;
use std::sync::Arc;
use std::time::Duration;
use stream::StreamSlots;

/// The Agent's state, owned by the app context.
pub struct AgentModule {
    resolver: RwLock<Arc<dyn ModelResolver>>,
    approvals: RwLock<Arc<dyn ApprovalHook>>,
    policy: RwLock<Arc<dyn RunPolicy>>,
    sections: RwLock<Vec<Arc<dyn SectionSource>>>,
    /// The toolkits runs are built from (the registry; a test's own).
    toolkits: RwLock<&'static [ToolGroup]>,
    /// The answers being written now, and the ones that just ended.
    runs: Arc<LiveTurns>,
    /// Who sent the messages that wait in the chats.
    follow_ups: Arc<Owners>,
    /// The model calls made for the chats outside their answers.
    folds: Arc<Folds>,
    /// The answers streaming now.
    slots: StreamSlots,
    /// The provider connection, built on first use.
    client: Mutex<Option<Arc<ModelClient>>>,
    turn_limit: RwLock<Duration>,
    plan: RwLock<Arc<dyn PlanSignIn>>,
    /// The voice surface: spoken approval windows, the mint's client.
    voice: voice::VoiceModule,
    /// The external data servers, their clients and answers being paged.
    mcp: mcp::ExternalData,
    /// Whose turn it is to export or import.
    transfers: transfer::service::Turns,
    /// The images, videos and sound of the chats.
    media: media::Media,
    /// The pages of connectors in the chats.
    apps: apps::Apps,
    /// The month the spend limit's warning was last given in.
    spend_warned: usage::spend_cap::Warned,
    /// The previous closes the charts are coloured against.
    previous_closes: tools::price_reference::PreviousCloses,
    /// What the chats were last told of what their bots keep.
    told_of_bots: bots::kept::Chats,
    /// The clock of what the app starts itself, and its waiting line.
    unattended: unattended::clock::Clock,
    /// The answers on their way to the alert channels.
    also_send: also_send::deliver::Lanes,
    /// The prices and orders the bots watch.
    watches: Arc<watches::Watching>,
    /// What happened to orders, for the automations that wait for it.
    happenings: Arc<routines::happenings::Happenings>,
    /// The chat apps the trader talks to the bots from.
    chat_apps: chat_apps::ChatApps,
    /// The AI engines and the programs started for them.
    #[cfg(feature = "desktop")]
    engines: engines::Engines,
}

impl Default for AgentModule {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentModule {
    pub fn new() -> Self {
        Self {
            resolver: RwLock::new(Arc::new(NoModelConfigured)),
            approvals: RwLock::new(Arc::new(safety::approval::AuditTrail)),
            policy: RwLock::new(Arc::new(DefaultPolicy)),
            sections: RwLock::new(Vec::new()),
            toolkits: RwLock::new(tools::TOOLKITS),
            runs: Arc::new(LiveTurns::default()),
            follow_ups: Arc::new(Owners::default()),
            folds: Arc::new(Folds::default()),
            slots: StreamSlots::default(),
            client: Mutex::new(None),
            turn_limit: RwLock::new(run::MAX_TURN),
            plan: RwLock::new(Arc::new(NoPlanSignIn)),
            voice: voice::VoiceModule::default(),
            mcp: mcp::ExternalData::default(),
            transfers: transfer::service::Turns::default(),
            media: media::Media::default(),
            apps: apps::Apps::default(),
            spend_warned: usage::spend_cap::Warned::default(),
            previous_closes: Default::default(),
            told_of_bots: Default::default(),
            unattended: unattended::clock::Clock::default(),
            also_send: Default::default(),
            watches: Default::default(),
            happenings: Default::default(),
            chat_apps: Default::default(),
            #[cfg(feature = "desktop")]
            engines: Default::default(),
        }
    }

    /// The previous closes the charts are coloured against.
    pub(crate) fn previous_closes(&self) -> &tools::price_reference::PreviousCloses {
        &self.previous_closes
    }

    /// What the chats were last told of what their bots keep.
    pub(crate) fn told_of_bots(&self) -> &bots::kept::Chats {
        &self.told_of_bots
    }

    pub(crate) fn transfers(&self) -> &transfer::service::Turns {
        &self.transfers
    }

    /// The clock of the answers OpenAlgo starts itself, and their line.
    pub fn unattended(&self) -> &unattended::clock::Clock {
        &self.unattended
    }

    /// The queues of what goes out to the alert channels.
    pub fn also_send(&self) -> &also_send::deliver::Lanes {
        &self.also_send
    }

    /// The prices and orders the bots watch.
    pub fn watches(&self) -> &Arc<watches::Watching> {
        &self.watches
    }

    pub(crate) fn happenings(&self) -> &Arc<routines::happenings::Happenings> {
        &self.happenings
    }

    /// The chat apps the trader talks to the bots from.
    pub fn chat_apps(&self) -> &chat_apps::ChatApps {
        &self.chat_apps
    }

    /// The AI engines and the programs started for them.
    #[cfg(feature = "desktop")]
    pub fn engines(&self) -> &engines::Engines {
        &self.engines
    }

    /// The toolkits a run is built from.
    pub fn toolkits(&self) -> &'static [ToolGroup] {
        *self.toolkits.read()
    }

    /// Build runs from other toolkits (a test's).
    #[cfg(test)]
    pub fn set_toolkits(&self, groups: &'static [ToolGroup]) {
        *self.toolkits.write() = groups;
    }

    /// The answers being written now, and the ones that just ended.
    pub fn runs(&self) -> Arc<LiveTurns> {
        self.runs.clone()
    }

    /// Who sent the messages that wait in the chats.
    pub fn follow_ups(&self) -> Arc<Owners> {
        self.follow_ups.clone()
    }

    /// The model calls made for the chats outside their answers: summaries
    /// and noticing passes.
    pub fn folds(&self) -> Arc<Folds> {
        self.folds.clone()
    }

    /// The stream slots.
    pub fn slots(&self) -> &StreamSlots {
        &self.slots
    }

    /// When the spend limit's warning was last given.
    pub(crate) fn spend_warned(&self) -> &usage::spend_cap::Warned {
        &self.spend_warned
    }

    /// The longest a turn may run.
    pub fn turn_limit(&self) -> Duration {
        *self.turn_limit.read()
    }

    /// Cut turns off sooner (a test of the limit).
    #[cfg(test)]
    pub fn set_turn_limit(&self, limit: Duration) {
        *self.turn_limit.write() = limit;
    }

    /// The provider connection, built once.
    pub fn client(&self) -> Result<Arc<ModelClient>, String> {
        let mut slot = self.client.lock();
        if let Some(c) = slot.as_ref() {
            return Ok(c.clone());
        }
        let c = Arc::new(ModelClient::new()?);
        *slot = Some(c.clone());
        Ok(c)
    }

    /// End every turn now (sign-out, lock, account reset, fresh start,
    /// quit): each ends with `done` (cancelled) and is stored as cancelled.
    /// End the sessions first: a question still being checked is refused by
    /// its session's end, or by the quit (`session::is_signed_in`).
    pub fn stop_all(&self) -> usize {
        // A ChatGPT sign-in waiting for approval stops too.
        self.plan().stop();
        // And one to a connector.
        self.mcp.sign_ins().stop();
        self.media.links().clear();
        self.apps.signed_out();
        self.folds.stop_all();
        let n = self.runs.stop_all();
        #[cfg(feature = "desktop")]
        self.engines.stop_all();
        if n > 0 {
            tracing::info!("Stopped {} Agent turn(s)", n);
        }
        n
    }

    /// Close the connections to Slack and Discord and wait until they are
    /// over; the next sign-in opens them again.
    pub async fn close_chat_apps(&self) {
        self.chat_apps.connections().close_all().await;
    }

    /// Wait until the stopped turns have stored what they had and the
    /// summaries and noticing after them are over, at most until `deadline`
    /// (the quit, after [`AgentModule::stop_all`]).
    pub async fn finish(&self, deadline: tokio::time::Instant) {
        let over = async {
            self.runs.wait_idle().await;
            self.folds.wait_idle().await;
            #[cfg(feature = "desktop")]
            self.engines.none_runs().await;
        };
        if tokio::time::timeout_at(deadline, over).await.is_err() {
            tracing::warn!("The Agent was still storing something after it was stopped");
        }
    }

    /// Wait until what a sign-out, a lock, a password change, a fresh start
    /// or a reset has stopped is over, at most [`STOPPED_WITHIN`]: an order
    /// on its way is answered and recorded while the app is still whole.
    pub async fn stopped(&self) {
        self.finish(tokio::time::Instant::now() + STOPPED_WITHIN)
            .await;
    }

    /// Who decides a run's model (the config lane's, once installed).
    pub fn resolver(&self) -> Arc<dyn ModelResolver> {
        self.resolver.read().clone()
    }

    /// Install the model resolver (at startup, or a test's fake).
    pub fn set_resolver(&self, resolver: Arc<dyn ModelResolver>) {
        *self.resolver.write() = resolver;
    }

    /// Where approval decisions are recorded.
    pub fn approvals(&self) -> Arc<dyn ApprovalHook> {
        self.approvals.read().clone()
    }

    /// Install the approval hook (the orders lane's audit, a test's spy).
    pub fn set_approvals(&self, hook: Arc<dyn ApprovalHook>) {
        *self.approvals.write() = hook;
    }

    /// Where a run reads the trader's Agent settings.
    pub fn policy(&self) -> Arc<dyn RunPolicy> {
        self.policy.read().clone()
    }

    /// Install the settings reader (the config lane's).
    pub fn set_policy(&self, policy: Arc<dyn RunPolicy>) {
        *self.policy.write() = policy;
    }

    /// The registered prompt section sources, in registration order.
    pub fn section_sources(&self) -> Vec<Arc<dyn SectionSource>> {
        self.sections.read().clone()
    }

    /// Register a prompt section source (the skills lane's SKILLS and
    /// EXTERNAL DATA sections).
    pub fn add_section_source(&self, source: Arc<dyn SectionSource>) {
        self.sections.write().push(source);
    }

    /// The external data servers.
    pub fn mcp(&self) -> &mcp::ExternalData {
        &self.mcp
    }

    /// The images, videos and sound of the chats.
    pub fn media(&self) -> &media::Media {
        &self.media
    }

    /// The pages of connectors in the chats.
    pub fn apps(&self) -> &apps::Apps {
        &self.apps
    }

    /// The ChatGPT plan's sign-in (none until the ChatGPT part installs it).
    pub fn plan(&self) -> Arc<dyn PlanSignIn> {
        self.plan.read().clone()
    }

    /// Install the ChatGPT plan's sign-in.
    pub fn set_plan(&self, plan: Arc<dyn PlanSignIn>) {
        *self.plan.write() = plan;
    }

    /// The voice surface.
    pub fn voice(&self) -> &voice::VoiceModule {
        &self.voice
    }
}

/// The longest a sign-out waits for the answers it stopped.
const STOPPED_WITHIN: Duration = Duration::from_secs(5);

/// How often the tapes of ended answers are swept.
const SWEEP_EVERY: Duration = Duration::from_secs(60);

/// At startup: from now on a browser session's answers, the summaries and
/// noticing passes made for it and its right to have waiting messages asked
/// end with it; tell the pages when an answer starts or ends, and ask what
/// waits in a chat when it is free; close runs a quit left `running` (they
/// never finished, so they are not history) and put what they were handed
/// back to wait; start the clock, which starts what the app starts itself
/// and ends the approvals that hold no longer, and what watches prices and
/// orders for the bots; then sweep the ended tapes once a minute. The task is owned by the app and ends with it.
pub fn start(app: &Arc<crate::state::AppState>) {
    let runs = app.agent.runs();
    let me = Arc::downgrade(app);
    runs.on_change({
        let me = me.clone();
        move |conversation, running| {
            if let Some(app) = me.upgrade() {
                events::turn_changed(&app, conversation, running);
            }
        }
    });
    runs.on_free({
        let me = me.clone();
        move |conversation| {
            if let Some(app) = me.upgrade() {
                follow_ups::chat_is_free(&app, conversation);
            }
        }
    });
    let (senders, folds) = (app.agent.follow_ups(), app.agent.folds());
    app.sessions.on_ended({
        let me = me.clone();
        move |ids| {
            senders.sessions_ended(ids);
            folds.sessions_ended(ids);
            runs.sessions_ended(ids);
            // The approvals that were tied to the app's own session.
            if let Some(app) = me.upgrade() {
                app.agent.unattended().ring();
            }
        }
    });
    let started = std::time::SystemTime::now();
    let (tidied, ready) = tokio::sync::oneshot::channel();
    unattended::clock::start(app, ready);
    watches::start(app);
    routines::happenings::start(app);
    app.spawn(async move {
        if let Some(app) = me.upgrade() {
            let now = app.now();
            if let Err(e) = app
                .blocking(move |c| {
                    let conn = c.sqlite.conn()?;
                    // The audit trail is in the logs database and outlives
                    // the chats it names: their ids are not given again.
                    let audited = safety::audit::store::highest_conversation(&*c.logs.conn()?)?;
                    conversations::store::raise_id_floor(&conn, audited)?;
                    follow_ups::store::unmark_all_steering(&conn)?;
                    conversations::store::close_interrupted_runs(&conn, now)
                })
                .await
            {
                tracing::warn!(
                    "Agent runs left open by the last quit could not be closed: {}",
                    e
                );
            }
            if let Err(e) = app.blocking(safety::audit::own_earlier_rows).await {
                tracing::warn!("Earlier Agent calls keep no bot of theirs: {}", e);
            }
            let sweep = move |c: &crate::state::AppState| media::store::sweep(c, started);
            if let Err(e) = app.blocking(sweep).await {
                tracing::warn!("The media of the chats could not be tidied: {}", e);
            }
            let sweep = move |c: &crate::state::AppState| apps::store::sweep(c, started);
            if let Err(e) = app.blocking(sweep).await {
                tracing::warn!("The pages of connectors could not be tidied: {}", e);
            }
            #[cfg(feature = "desktop")]
            engines::start(&app).await;
            if let Err(e) = app.blocking(skills::service::settle_names).await {
                tracing::warn!("The uploaded skills could not be renamed: {}", e);
            }
        }
        let _ = tidied.send(());
        let mut tick = tokio::time::interval(SWEEP_EVERY);
        loop {
            tick.tick().await;
            let Some(app) = me.upgrade() else { return };
            if app.shutdown.is_cancelled() {
                return;
            }
            app.agent.runs.sweep();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::contract::approval::{Decision, DecisionScope};
    use super::contract::model::ModelError;
    use super::contract::policy::RunSettings;
    use super::contract::tool::{BotScope, Capabilities, Surface};
    use super::prompts::PromptSection;
    use super::*;
    use crate::state::AppState;
    use async_trait::async_trait;

    struct Policy;
    impl RunPolicy for Policy {
        fn settings(&self, _: &AppState, _: Surface) -> RunSettings {
            RunSettings {
                trading_enabled: true,
                ..Default::default()
            }
        }
    }

    struct Skills;
    impl SectionSource for Skills {
        fn sections(
            &self,
            _: &AppState,
            _: Surface,
            _: &Capabilities,
            _: &BotScope,
        ) -> Vec<PromptSection> {
            vec![PromptSection::new("skills", "SKILLS", "x", 52)]
        }
    }

    struct Spy;
    #[async_trait]
    impl ApprovalHook for Spy {
        async fn decided(&self, _: &Arc<AppState>, _: &DecisionScope, _: &[Decision]) {}
        async fn abandoned(&self, _: &Arc<AppState>, _: &str) {}
    }

    /// Until a lane installs its own, a run is refused at the setup gate,
    /// trades nothing and adds no sections; installing replaces each.
    #[tokio::test]
    async fn each_hook_starts_safe_and_can_be_installed() {
        let t =
            crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
        let m = AgentModule::new();
        assert!(!m.resolver().is_configured(&t.ctx));
        assert!(matches!(
            m.resolver().resolve(&t.ctx, None).await,
            Err(ModelError::NotConfigured(_))
        ));
        assert!(!m.policy().settings(&t.ctx, Surface::Chat).trading_enabled);
        assert!(m.section_sources().is_empty());
        m.set_policy(Arc::new(Policy));
        m.add_section_source(Arc::new(Skills));
        m.set_approvals(Arc::new(Spy));
        m.set_resolver(Arc::new(NoModelConfigured));
        assert!(m.policy().settings(&t.ctx, Surface::Chat).trading_enabled);
        assert_eq!(m.section_sources().len(), 1);
    }

    /// The order audit outlives the chats it names, in a database of its own.
    /// A chat begun after a start takes no number a row there carries, or it
    /// would show the orders of a deleted chat as its own.
    #[tokio::test]
    async fn a_start_numbers_chats_past_the_ones_the_audit_names() {
        let t =
            crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
        let conn = t.ctx.sqlite.conn().unwrap();
        // Before this test's first await, so the start has read nothing yet.
        let sql = "INSERT INTO ag_audit (ts, phase, tool, conversation_id) VALUES ('t', 'attempt', 'place_order', 40)";
        t.ctx.logs.conn().unwrap().execute(sql, []).unwrap();
        start(&t.ctx);
        let floor = || {
            let sql = "SELECT highest FROM ag_conversation_id_floor";
            conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap()
        };
        let raised = async {
            while floor() < 40 {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(60), raised)
            .await
            .expect("the start passes the audit's chats");
        let new =
            conversations::store::create_conversation(&conn, "trader", None, "chat", t.ctx.now())
                .unwrap();
        assert_eq!(new.id, 41);
    }

    /// The app quit while a message was being handed to an answer: after the
    /// next start it is in the list again, for the trader to send.
    #[tokio::test]
    async fn a_start_lets_what_the_last_answer_was_handed_wait_again() {
        use follow_ups::store::{keep, list, mark_steering, NewWaiting};
        let t =
            crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
        let conn = t.ctx.sqlite.conn().unwrap();
        let now = t.ctx.now();
        let chat = conversations::store::create_conversation(&conn, "trader", None, "chat", now)
            .unwrap()
            .id;
        let message = NewWaiting {
            conversation_id: chat,
            user_id: "trader",
            content: "And INFY?",
            options: &serde_json::Map::new(),
            files: &[],
            attachments: None,
        };
        keep(&conn, &message, now).unwrap();
        let id = list(&conn, chat).unwrap()[0].id;
        assert!(mark_steering(&conn, chat, &[id]).unwrap());
        start(&t.ctx);
        let waits = async {
            while list(&conn, chat).unwrap()[0].steering {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(60), waits)
            .await
            .expect("the start puts it back");
    }
}
