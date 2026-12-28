//! A client names a return. Only the host can supply its position and classification.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    Scan,
    Mark(u32),
    Rename(u32, String),
    SetDestination(Option<u32>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fix {
    pub id: u32,
    pub name: String,
    pub position: [f64; 3],
    pub uncertainty_m: f64,
    pub confirmed: bool,
    pub stale: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Chart {
    pub contacts: Vec<Fix>,
    pub destination: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub chart: Chart,
    pub returns: Vec<Fix>,
    pub cooldown_s: f64,
    pub blank_s: f64,
    pub radio: String,
    pub warning: bool,
    pub pulse: Option<[f64; 3]>,
}
