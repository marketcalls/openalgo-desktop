//! One engine as the page shows it (the web's `EngineSnapshot`), from what is
//! known and kept of it: nothing is started for it.
//!
//! The page is the web's, so every field it reads is here. What OpenAlgo
//! Desktop does not do stands in it as not offered: it installs no engine,
//! signs none in, keeps no key of one and starts no safety test by itself.

use super::commands;
use crate::agent::engines::known::Look;
use crate::agent::engines::programs::find::{Found, Program};
use crate::agent::engines::rows::{self, About};
use crate::agent::engines::sign_in::{Account, SignIn};
use crate::agent::engines::spec::Spec;
use crate::agent::engines::standing;
use crate::agent::engines::store::{Confinement, Kept, Tested};
use serde_json::{json, Map, Value};
use std::path::Path;

/// What is under way for an engine now.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub testing: bool,
    pub looking: bool,
}

pub fn of(spec: &Spec, look: Option<&Look>, kept: &Kept, now: Now) -> Value {
    let account = match look.map(|look| &look.sign_in) {
        Some(SignIn::In(account)) => Some(account),
        _ => None,
    };
    let changed = has_changed(look, kept);
    let untested = changed || kept.confinement == Confinement::Untested;
    let refusal = test_refusal(spec, look, now);
    let passed = kept.confinement == Confinement::Confined;
    let switched_off = passed && !kept.enabled;
    let first = !now.testing && refusal.is_none() && !switched_off && (changed || !passed);
    let mut all = json!({
        "kind": spec.kind,
        "title": spec.title,
        "available": true,
        "unavailable_reason": null,
        "cli_path": kept.by_hand,
        "account": account.and_then(Account::label),
        "sign_in_method": account.map(Account::method),
        "confinement": if untested { "untested" } else { kept.confinement.as_str() },
        "changed_since_test": changed,
        "testing": now.testing,
        "last_test": kept.tested.as_ref().map(last_test),
        "test_refusal": refusal,
        "test_paid_with": match account {
            Some(account) if account.by_key => "api_key",
            Some(_) => "account",
            None => "either",
        },
        "set_up_step": first.then_some("test"),
        "checking": now.looking,
        "confinement_reason": match kept.confinement {
            Confinement::CannotConfine => kept.reason.as_deref(),
            _ => None,
        },
        "enabled": kept.enabled,
        "switched_off": switched_off,
        "docs_url": spec.about,
        "models": account.and(rows::about(spec.kind)).map(models),
        "checked_at": look.map(|look| look.at.timestamp()),
    });
    let parts = [program(spec, look), not_offered()];
    if let Some(all) = all.as_object_mut() {
        all.extend(parts.into_iter().flatten());
    }
    all
}

/// Of its program: whether there is one, where, and what signs it in. One that
/// an administrator's rules keep away was not looked for: it reads as found
/// and not usable, with the reason.
fn program(spec: &Spec, look: Option<&Look>) -> Map<String, Value> {
    let found = look.map(|look| &look.found);
    let (program, path): (Option<&Program>, _) = match found {
        Some(Found::Ready(program) | Found::TooOld(program)) => {
            (Some(program), Some(program.path.as_path()))
        }
        Some(Found::Unusable(path, _)) => (None, Some(path.as_path())),
        Some(Found::Missing) | None => (None, None),
    };
    let managed = look.is_some_and(|look| look.managed.is_some());
    let missing = matches!(found, Some(Found::Missing)) && !managed;
    let too_old = matches!(found, Some(Found::TooOld(_)));
    let reason = look.and_then(|look| standing::usable(look, spec).err());
    let said = look.map(|look| &look.sign_in);
    let mut of = match program {
        Some(program) => commands::of(spec, &program.path),
        None => json!({
            "sign_in_command": null, "sign_out_command": null, "command_prompt_forms": {},
        }),
    };
    of["installed"] = json!(!missing);
    let path = path.map(Path::to_string_lossy);
    of["path"] = json!(path);
    of["candidates"] = json!(path.into_iter().collect::<Vec<_>>());
    of["version"] = json!(program.map(|p| p.version.to_string()));
    of["needs_update"] = json!(too_old);
    of["signed_in"] = match said {
        Some(SignIn::In(_)) => json!(true),
        Some(SignIn::Out) => json!(false),
        Some(SignIn::Unknown) | None => Value::Null,
    };
    of["reason"] = json!(reason.filter(|_| !missing));
    of["install_command"] = json!(spec.install);
    match of {
        Value::Object(of) => of,
        _ => Map::new(),
    }
}

/// What the page has room for and OpenAlgo Desktop does not do.
fn not_offered() -> Map<String, Value> {
    let none = json!({
        "retesting": false,
        "test_waiting": false,
        "tests_after_sign_in": false,
        "signing_in": false,
        "loads_personal_instructions": false,
        "tripped_by": [],
        "sandbox_blocked": false,
        "own_copy": null,
        "keys": [],
        "sign_in_kind": "terminal",
        "sign_in_account": null,
        "sign_in_per_provider": false,
        "can_sign_out": false,
        "holds_sign_in": false,
        "sign_ins": [],
        "signs_in_own_home": false,
        "link_hosts": [],
        "models_note": null,
        "test_model": null,
        "test_note": null,
        "command_sandbox": null,
    });
    match none {
        Value::Object(none) => none,
        _ => Map::new(),
    }
}

/// Whether what passed is not what is there. Not known of one that is not
/// signed in, or was not looked at.
fn has_changed(look: Option<&Look>, kept: &Kept) -> bool {
    let now = look.and_then(|look| look.fingerprint.as_ref());
    kept.confinement == Confinement::Confined && now.is_some() && now != kept.fingerprint.as_ref()
}

/// Why its safety test cannot run now.
fn test_refusal(spec: &Spec, look: Option<&Look>, now: Now) -> Option<String> {
    let title = spec.title;
    let Some(look) = look else {
        return Some(format!(
            "OpenAlgo is looking for {title}. Try again in a moment."
        ));
    };
    if let Err(why) = standing::usable(look, spec) {
        return Some(why);
    }
    match look.sign_in {
        SignIn::Out => Some(format!(
            "Sign in to {title} first, then choose Check again."
        )),
        SignIn::Unknown => Some(standing::sign_in_unsaid(title)),
        SignIn::In(_) if now.testing => Some(standing::being_tested(title)),
        SignIn::In(_) => None,
    }
}

fn last_test(test: &Tested) -> Value {
    json!({
        "result": test.result,
        "message": test.message,
        "at": test.at,
        "automatic": false,
        "version": test.version,
        "refused": false,
    })
}

fn models(engine: &About) -> Value {
    let options: Vec<Value> = engine
        .models
        .iter()
        .map(|(id, label)| json!({"id": id, "label": label}))
        .collect();
    json!({"source": "openalgo", "default": null, "options": options})
}
