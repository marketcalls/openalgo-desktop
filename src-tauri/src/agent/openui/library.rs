//! What the browser's two view libraries hold: their components, and each
//! component's parameters, in the order a call passes them.
//!
//! `docs/prompt/openui-components.json` is written by
//! `scripts/generate-openui-prompt.mjs` from the libraries the browser draws
//! with, and is compiled in, so the server and the page can never name two
//! different sets.

use super::tree::{Call, N};
use serde::Deserialize;
use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

/// The root of a view drawn with the dashboard library.
pub const DASHBOARD: &str = "Dashboard";

/// The root of every other view.
pub const COL: &str = "Col";

/// The parts of the web's dashboard library that draw a map. The files they
/// draw from leave Gilgit, Skardu, Muzaffarabad and Aksai Chin out of India,
/// so no view shows one here: neither list below names them, and a program
/// that does is told what to draw in their place.
pub const MAPS: [&str; 2] = ["GeoMap", "PointMap"];

/// What [`Parameter::holds`] says of one that draws figures.
pub const FIGURE: &str = "figure";

const COMPONENTS: &str = include_str!("../../../../docs/prompt/openui-components.json");

#[derive(Debug, Deserialize)]
pub struct Parameter {
    pub name: String,
    #[serde(default)]
    pub required: bool,
    /// `figure` for the values it draws, `text`, `size`, `options`.
    #[serde(default)]
    pub holds: Option<String>,
    /// The words it takes, when only those.
    #[serde(default, rename = "enum")]
    pub words: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct Library {
    pub root: String,
    pub components: BTreeSet<String>,
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub functions: BTreeSet<String>,
    #[serde(default)]
    pub parameters: HashMap<String, Vec<Parameter>>,
}

impl Library {
    /// The arguments of a component by the name of their parameter.
    pub fn arguments<'c>(&self, call: &'c Call) -> Vec<(&Parameter, &'c N)> {
        let parameters = match self.parameters.get(&*call.name) {
            Some(parameters) if !call.at => parameters.as_slice(),
            _ => &[],
        };
        parameters.iter().zip(&call.args).collect()
    }
}

/// The argument passed for the parameter `name`.
pub fn argument<'c>(args: &[(&Parameter, &'c N)], name: &str) -> Option<&'c N> {
    let found = args.iter().find(|(parameter, _)| parameter.name == name);
    found.map(|(_, node)| *node)
}

#[derive(Deserialize)]
struct Libraries {
    #[serde(flatten)]
    agent: Library,
    dashboard: Library,
}

static LIBRARIES: LazyLock<Option<Libraries>> = LazyLock::new(|| {
    serde_json::from_str(COMPONENTS)
        .inspect_err(|e| tracing::error!("The view libraries' list could not be read: {e}"))
        .ok()
});

/// The library a view rooted at `root` is drawn with: the dashboard library
/// for `Dashboard`, the agent's own for anything else.
pub fn library(root: &str) -> Option<&'static Library> {
    let both = LIBRARIES.as_ref()?;
    Some(if root == DASHBOARD {
        &both.dashboard
    } else {
        &both.agent
    })
}
