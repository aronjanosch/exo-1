//! `content/tuning/sound.json`: the part of the mix the owner judges in play.
use sound_core::Mix;
use std::collections::BTreeMap;

/// Every field required, none unknown.
pub fn mix_from_json(s: &str) -> Result<Mix, String> {
    let mut v: BTreeMap<String, f32> = content_core::parse_strict("sound.json", s)?;
    let mut take = |k: &str| v.remove(k).filter(|x| x.is_finite()).ok_or_else(|| format!("sound.json: {k} missing or not a number"));
    let mix = Mix { set_down_db: take("set_down_db")?, latch_db: take("latch_db")?, catch_db: take("catch_db")?, slam_db: take("slam_db")?, lasting_db: take("lasting_db")?, hum_db: take("hum_db")?, quiet_db: take("quiet_db")?, stop_db: take("stop_db")?, lamp_db: take("lamp_db")?, start_db: take("start_db")?, click_db: take("click_db")?, slam_mps: take("slam_mps")? };
    match v.keys().next() {
        Some(k) => Err(format!("sound.json: unknown field {k}")),
        None => Ok(mix),
    }
}
