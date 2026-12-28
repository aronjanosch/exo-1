//! Ship receiver, shared chart and crew commands. The host alone resolves contacts.
use bevy::math::DVec3;
use bevy::prelude::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Contact {
    pub name: String,
    pub position: DVec3,
    pub uncertainty_m: f64,
    pub confirmed: bool,
    pub stale: bool,
}

#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct CrewMap {
    pub contacts: BTreeMap<u32, Contact>,
    pub destination: Option<u32>,
}

#[derive(Resource, Default)]
pub struct Sensors {
    pub returns: BTreeMap<u32, Contact>,
    pub cooldown_s: f64,
    pub blank_s: f64,
    pub radio: String,
    pub warning: bool,
}

#[derive(Message, Clone, Debug)]
pub enum MapAction {
    Scan,
    Mark(u32),
    Rename(u32, String),
    SetDestination(Option<u32>),
}

#[derive(Message, Clone, Copy)]
pub struct ScanPulse {
    pub origin: DVec3,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<CrewMap>().init_resource::<Sensors>().add_message::<MapAction>().add_message::<ScanPulse>();
}
