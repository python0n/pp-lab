//! pp_lab: recalculates scores with a chosen pp formula.
//!
//! Input (stdin, JSON):
//!   {"variant": "osu_2025_10", "scores": [{"id": 1, "map": "/path/123.osu", "mode": 0,
//!     "mods": 72, "n300": 500, "n100": 3, "n50": 0, "ngeki": 0, "nkatu": 0,
//!     "nmiss": 0, "combo": 812, "score": 12345678}, ...]}
//! Output (stdout, JSON): a list in the same order:
//!   [{"id": 1, "pp": 312.5, "stars": 6.1, "aim": .., "speed": .., "acc": .., "fl": .., "reading": .., "error": null}]
//!
//! Calculator: instead of hit counts "acc" (e.g. 98.5) can be given and "combo" left out,
//! then a full combo is calculated; without "n300" the remaining objects count as 300s.
//! The output also has the map's "max_combo".
//!
//! `pp_lab --variants` prints the supported variants.

use std::collections::HashMap;
use std::io::{self, Read};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

const NIGHTCORE: u32 = 512;
const DOUBLETIME: u32 = 64;
const RELAX: u32 = 128;

/// (id, modes, technical description)
const VARIANTS: &[(&str, &[u8], &str)] = &[
    ("tsg", &[0, 1, 2, 3], "akatsuki-pp b96019f - bancho.py's default formula"),
    ("osu_2026_07", &[0, 1, 2, 3], "rosu-pp pp-update 072ed25 - osu! since July 2026"),
    ("osu_2025_10", &[0, 1, 2, 3], "rosu-pp 4.0 - osu! Oct 2025 - Jul 2026"),
    ("osu_2025_03", &[0], "rosu-pp-older osu_2025"),
    ("osu_2024", &[0], "rosu-pp-older osu_2024"),
    ("osu_2022", &[0], "rosu-pp-older osu_2022"),
    ("osu_2021_nov", &[0], "rosu-pp-older osu_2021_november"),
    ("osu_2021_jul", &[0], "rosu-pp-older osu_2021_july"),
    ("osu_2021_jan", &[0], "rosu-pp-older osu_2021_january"),
    ("osu_2019", &[0], "rosu-pp-older osu_2019"),
    ("osu_2018", &[0], "rosu-pp-older osu_2018"),
    ("osu_2015_apr", &[0], "rosu-pp-older osu_2015_april"),
    ("osu_2015_feb", &[0], "rosu-pp-older osu_2015_february"),
    ("osu_2014_jul", &[0], "rosu-pp-older osu_2014_july"),
    ("osu_2014_may", &[0], "rosu-pp-older osu_2014_may"),
    ("skill", &[0], "proposal: skill estimate from rosu-pp pp-update strains"),
    ("skill_v2", &[0], "proposal v2: like skill, misses bounded per object"),
];

#[derive(Deserialize)]
struct Input {
    variant: String,
    scores: Vec<ScoreInput>,
}

#[derive(Deserialize, Clone)]
struct ScoreInput {
    id: i64,
    map: String,
    #[serde(default)]
    mode: u8,
    #[serde(default)]
    mods: u32,
    #[serde(default)]
    n300: Option<u32>,
    #[serde(default)]
    n100: u32,
    #[serde(default)]
    n50: u32,
    #[serde(default)]
    ngeki: u32,
    #[serde(default)]
    nkatu: u32,
    #[serde(default)]
    nmiss: u32,
    #[serde(default)]
    combo: Option<u32>,
    #[serde(default)]
    score: u64,
    /// accuracy in % instead of hit counts (calculator)
    #[serde(default)]
    acc: Option<f64>,
}

#[derive(Serialize, Default)]
struct ScoreOutput {
    id: i64,
    pp: f64,
    stars: f64,
    aim: f64,
    speed: f64,
    acc: f64,
    fl: f64,
    reading: f64,
    max_combo: u32,
    error: Option<String>,
}

fn clean(x: f64) -> f64 {
    if x.is_finite() { (x * 1000.0).round() / 1000.0 } else { 0.0 }
}

fn out(id: i64, pp: f64, stars: f64) -> ScoreOutput {
    ScoreOutput { id, pp: clean(pp), stars: clean(stars), ..Default::default() }
}

fn fail(id: i64, msg: String) -> ScoreOutput {
    ScoreOutput { id, error: Some(msg), ..Default::default() }
}

fn osu_acc(s: &ScoreInput) -> f64 {
    let n300 = s.n300.unwrap_or(0);
    let total = n300 + s.n100 + s.n50 + s.nmiss;
    if total == 0 {
        return 100.0;
    }
    (300.0 * n300 as f64 + 100.0 * s.n100 as f64 + 50.0 * s.n50 as f64) / (300.0 * total as f64) * 100.0
}

fn mods_of(s: &ScoreInput) -> u32 {
    // like bancho: NC counts as DT
    if s.mods & NIGHTCORE != 0 { s.mods | DOUBLETIME } else { s.mods }
}

// ---------- bancho.py's formula (akatsuki-pp) ----------

/// Relax on osu!standard: akatsuki-pp's osu_2019 formula, called the same way as
/// akatsuki-pp-py (bancho.py's binding) does in `Calculator.performance()` for RX.
fn calc_tsg_relax(map: &akatsuki_pp::Beatmap, s: &ScoreInput) -> ScoreOutput {
    let mut pp = akatsuki_pp::osu_2019::OsuPP::new(map).mods(mods_of(s));
    if let Some(c) = s.combo {
        pp = pp.combo(c as usize);
    }
    if s.acc.is_none() {
        if let Some(n) = s.n300 {
            pp = pp.n300(n as usize);
        }
        pp = pp.n100(s.n100 as usize).n50(s.n50 as usize);
    }
    pp = pp.misses(s.nmiss as usize);
    if let Some(a) = s.acc {
        pp = pp.accuracy(a as f32);
    }
    let r = pp.calculate();
    let mut o = out(s.id, r.pp, r.difficulty.stars);
    o.max_combo = r.difficulty.max_combo as u32;
    o.aim = clean(r.pp_aim);
    o.speed = clean(r.pp_speed);
    o.acc = clean(r.pp_acc);
    o.fl = clean(r.pp_flashlight);
    o
}

fn calc_tsg(map: &akatsuki_pp::Beatmap, s: &ScoreInput) -> ScoreOutput {
    use akatsuki_pp::{AnyPP, GameMode, PerformanceAttributes};
    if s.mode == 0 && mods_of(s) & RELAX != 0 {
        return calc_tsg_relax(map, s);
    }
    let mode = match s.mode {
        1 => GameMode::Taiko,
        2 => GameMode::Catch,
        3 => GameMode::Mania,
        _ => GameMode::Osu,
    };
    let mut pp = AnyPP::new(map).mode(mode).mods(mods_of(s)).n_misses(s.nmiss as usize);
    if let Some(c) = s.combo {
        pp = pp.combo(c as usize);
    }
    if let Some(a) = s.acc {
        pp = pp.accuracy(a);
    } else {
        if let Some(n) = s.n300 {
            pp = pp.n300(n as usize);
        }
        pp = pp
            .n100(s.n100 as usize)
            .n50(s.n50 as usize)
            .n_geki(s.ngeki as usize)
            .n_katu(s.nkatu as usize);
    }
    let r = pp.calculate();
    let mut o = out(s.id, r.pp(), r.stars());
    o.max_combo = r.max_combo() as u32;
    match r {
        PerformanceAttributes::Osu(a) => {
            o.aim = clean(a.pp_aim);
            o.speed = clean(a.pp_speed);
            o.acc = clean(a.pp_acc);
            o.fl = clean(a.pp_flashlight);
        }
        PerformanceAttributes::Taiko(a) => {
            o.speed = clean(a.pp_difficulty);
            o.acc = clean(a.pp_acc);
        }
        PerformanceAttributes::Mania(a) => {
            o.speed = clean(a.pp_difficulty);
        }
        PerformanceAttributes::Catch(_) => {}
    }
    o
}

// ---------- rosu-pp 4.0 (osu! Oct 2025) and pp-update (osu! Jul 2026) ----------
// The same code for both library versions: they differ only in the crate path
// and the pp_reading field, which exists only in the newer one.

macro_rules! rosu_calc {
    ($krate:ident, $map:expr, $s:expr, $reading:expr) => {{
        use $krate::{any::PerformanceAttributes, model::mode::GameMode, Performance};
        let s: &ScoreInput = $s;
        let mode = match s.mode {
            1 => GameMode::Taiko,
            2 => GameMode::Catch,
            3 => GameMode::Mania,
            _ => GameMode::Osu,
        };
        let mut perf = Performance::new($map)
            .mode_or_ignore(mode)
            .mods(mods_of(s))
            .lazer(false)
            .misses(s.nmiss);
        if let Some(c) = s.combo {
            perf = perf.combo(c);
        }
        if let Some(a) = s.acc {
            perf = perf.accuracy(a);
        } else {
            if let Some(n) = s.n300 {
                perf = perf.n300(n);
            }
            perf = perf.n100(s.n100).n50(s.n50).n_geki(s.ngeki).n_katu(s.nkatu);
        }
        if s.mode == 0 && s.score > 0 {
            // stable: estimating slider breaks uses the score
            perf = perf.legacy_total_score(s.score.min(u32::MAX as u64) as u32);
        }
        match perf.checked_calculate() {
            Err(_) => fail(s.id, "map flagged as suspicious".into()),
            Ok(r) => {
                let mut o = out(s.id, r.pp(), r.stars());
                o.max_combo = r.max_combo();
                match r {
                    PerformanceAttributes::Osu(a) => {
                        o.aim = clean(a.pp_aim);
                        o.speed = clean(a.pp_speed);
                        o.acc = clean(a.pp_acc);
                        o.fl = clean(a.pp_flashlight);
                        o.reading = clean($reading(&a));
                    }
                    PerformanceAttributes::Taiko(a) => {
                        o.speed = clean(a.pp_difficulty);
                        o.acc = clean(a.pp_acc);
                    }
                    PerformanceAttributes::Mania(a) => {
                        o.speed = clean(a.pp_difficulty);
                    }
                    PerformanceAttributes::Catch(_) => {}
                }
                o
            }
        }
    }};
}

fn calc_rosu4(map: &rosu_pp::Beatmap, s: &ScoreInput) -> ScoreOutput {
    rosu_calc!(rosu_pp, map, s, |_a: &rosu_pp::osu::OsuPerformanceAttributes| 0.0)
}

fn calc_rosu_next(map: &rosu_pp_next::Beatmap, s: &ScoreInput) -> ScoreOutput {
    rosu_calc!(rosu_pp_next, map, s, |a: &rosu_pp_next::osu::OsuPerformanceAttributes| a.pp_reading)
}

// ---------- proposal "skill" (osu!std only) ----------
//
// The play is worth as much as the skill a player needs for this exact result.
//
// 1. Difficulty of every part of the map is taken from the current osu! formula
//    (rosu-pp pp-update): aim per strain section, tapping and reading per object,
//    flashlight per section when FL is on. Each value is turned into the same units
//    as the map's rating of that skill.
// 2. A player with skill S (a multiple of the map's ratings) misses an object of
//    difficulty D with a chance of about (D / S)^BETA. Summed over the whole map
//    this is the expected number of misses, lambda(S) = C / S^BETA.
// 3. The skill for the play is the S at which this many misses (or fewer) happens
//    in half of the attempts: lambda(S) = median target for the miss count.
//    Length, hard spikes and where misses probably happened all come out of this.
// 4. Accuracy is valued from the timing spread estimated from 300/100/50 on circles.

const SK_BETA: f64 = 20.0;
/// objects per skill at which the length factor is 1
const SK_REF_OBJECTS: f64 = 300.0;
const SK_SKILL_NORM: f64 = 1.5;
/// v2: skills are combined like in osu!, otherwise one-skill maps (pure streams) got
/// the scale multiplier without losing anything on the combination
const SK_SKILL_NORM_V2: f64 = 1.1;
const SK_TOTAL_NORM: f64 = 1.1;
const SK_MULT: f64 = 1.55;
/// v2: scale (kept separate so v2 can be tuned without touching v1)
const SK_MULT_V2: f64 = 1.47;
/// v2 consistency: pp *= played^SK_PLAYED_EXP / (1 + misses / SK_MISS_SCALE),
/// played = part of the map without misses
const SK_PLAYED_EXP: f64 = 3.0;
const SK_MISS_SCALE: f64 = 25.0;
const SK_ACC_K: f64 = 3000.0;
const SK_ACC_EXP: f64 = 1.6;

/// Decay-weighted average of the hardest entries (0.9^k): a map that is equally hard
/// everywhere gets exactly its value, so entry / ref is "how much harder than the map's rating".
fn sk_ref(values: &[f64]) -> f64 {
    let mut v: Vec<f64> = values.iter().copied().filter(|x| x.is_finite() && *x > 0.0).collect();
    v.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let (mut sum, mut wsum, mut w) = (0.0, 0.0, 1.0);
    for x in v.iter().take(200) {
        sum += x * w;
        wsum += w;
        w *= 0.9;
    }
    if wsum > 0.0 { sum / wsum } else { 0.0 }
}

/// Expected misses of a player exactly at the map's rating, without the 1/S^BETA part.
/// `gamma` turns the library's raw values into rating units (rating ~ value^gamma).
fn sk_hazard(values: &[f64], weight: f64, gamma: f64, cap: bool) -> f64 {
    let r = sk_ref(values);
    if r <= 0.0 {
        return 0.0;
    }
    values
        .iter()
        .filter(|x| x.is_finite() && **x > 0.0)
        // v2: nothing counts as harder than the map's own rating, so a long map that is
        // equally hard everywhere cannot pile up an unlimited length bonus
        .map(|x| weight * (if cap { (x / r).min(1.0) } else { x / r }).powf(gamma * SK_BETA))
        .sum()
}

/// Expected misses at which `misses` or fewer happen in half of the attempts
/// (Poisson median; ln 2 for a full combo, about misses + 2/3 later).
fn sk_target(misses: f64) -> f64 {
    let m = misses.max(0.0);
    m + 2.0 / 3.0 + (std::f64::consts::LN_2 - 2.0 / 3.0) * (-m).exp()
}

/// Rating to pp, the same curves the current osu! formula uses
/// (aim, tapping, reading: 4 * r^3, flashlight: 25 * r^2).
fn sk_base(rating: f64) -> f64 {
    if !(rating > 0.0) {
        return 0.0;
    }
    4.0 * rating.powi(3)
}

fn sk_base_fl(rating: f64) -> f64 {
    if !(rating > 0.0) {
        return 0.0;
    }
    25.0 * rating.powi(2)
}

fn sk_norm(p: f64, xs: &[f64]) -> f64 {
    xs.iter().map(|x| x.max(0.0).powf(p)).sum::<f64>().powf(1.0 / p)
}

fn sk_erf(x: f64) -> f64 {
    // Abramowitz-Stegun 7.1.26
    let s = x.signum();
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * x);
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592)
            * t
            * (-x * x).exp();
    s * y
}

fn sk_erfinv(p: f64) -> f64 {
    let p = p.clamp(-0.999_999, 0.999_999);
    // Winitzki start, then Newton steps on erf
    let a = 0.147;
    let ln = (1.0 - p * p).ln();
    let t = 2.0 / (std::f64::consts::PI * a) + ln / 2.0;
    let mut x = p.signum() * ((t * t - ln / a).sqrt() - t).sqrt();
    for _ in 0..3 {
        let err = sk_erf(x) - p;
        x -= err / (2.0 / std::f64::consts::PI.sqrt() * (-x * x).exp());
    }
    x
}

/// Timing spread (ms, real time) estimated from the circles' judgements.
fn sk_deviation(n_circles: u32, n100: u32, n50: u32, misses: u32, great_window: f64) -> Option<f64> {
    if n_circles == 0 || great_window <= 0.0 {
        return None;
    }
    // like osu!: anything worse than a 300 is put on circles first
    let missed = misses.min(n_circles);
    let hit = (n_circles - missed) as f64;
    if hit < 1.0 {
        return None;
    }
    let bad = ((n100 + n50) as f64).min(hit);
    // +0.5 / +1: a short perfect run is weaker proof than a long one
    let p300 = ((hit - bad) + 0.5) / (hit + 1.0);
    if p300 <= 0.0 {
        return None;
    }
    let z = sk_erfinv(p300) * std::f64::consts::SQRT_2;
    if !(z > 0.0) {
        return None;
    }
    Some((great_window / z).max(3.0))
}

struct SkMapDiff {
    attrs: rosu_pp_next::osu::OsuDifficultyAttributes,
    /// expected misses of a player exactly at the map's ratings (v1)
    c: f64,
    /// the same with every part capped at the map's rating (v2)
    c_capped: f64,
    skills: f64,
    objects: f64,
}

fn sk_difficulty(map: &rosu_pp_next::Beatmap, mods: u32) -> Result<SkMapDiff, String> {
    use rosu_pp_next::{any::DifficultyAttributes, any::Strains, Difficulty};
    let diff = Difficulty::new().mods(mods).lazer(false);
    let attrs = match diff.checked_calculate(map) {
        Ok(DifficultyAttributes::Osu(a)) => a,
        Ok(_) => return Err("not an osu!std map".into()),
        Err(_) => return Err("map flagged as suspicious".into()),
    };
    let st = match diff.strains(map) {
        Strains::Osu(s) => s,
        _ => return Err("not an osu!std map".into()),
    };
    let objects = (attrs.n_circles + attrs.n_sliders + attrs.n_spinners) as f64;
    let section_weight = |len: usize| if len > 0 { objects / len as f64 } else { 0.0 };
    let mut c = 0.0;
    let mut skills = 0.0;
    let mut c_capped = 0.0;
    let mut add = |values: &[f64], weight: f64, gamma: f64| {
        c += sk_hazard(values, weight, gamma, false);
        c_capped += sk_hazard(values, weight, gamma, true);
        skills += 1.0;
    };
    if attrs.aim > 0.0 {
        add(&st.aim, section_weight(st.aim.len()), 0.63);
    }
    if attrs.speed > 0.0 {
        add(&st.speed, 1.0, 0.5);
    }
    if attrs.reading > 0.0 {
        add(&st.reading, 1.0, 0.5);
    }
    if mods & 1024 != 0 && attrs.flashlight > 0.0 {
        add(&st.flashlight, section_weight(st.flashlight.len()), 0.5);
    }
    Ok(SkMapDiff { attrs, c, c_capped, skills, objects })
}

fn calc_skill(d: &SkMapDiff, s: &ScoreInput, v2: bool) -> ScoreOutput {
    use rosu_pp_next::osu::OsuPerformance;
    let a = &d.attrs;
    let m = mods_of(s);

    // hit counts (also for "acc" from the calculator) and the effective miss count,
    // which in stable also guesses slider breaks from the combo
    let mut perf = OsuPerformance::new(a.clone()).mods(m).lazer(false).misses(s.nmiss);
    if let Some(c) = s.combo {
        perf = perf.combo(c);
    }
    if let Some(acc) = s.acc {
        perf = perf.accuracy(acc);
    } else {
        if let Some(n) = s.n300 {
            perf = perf.n300(n);
        }
        perf = perf.n100(s.n100).n50(s.n50);
    }
    if s.score > 0 {
        perf = perf.legacy_total_score(s.score.min(u32::MAX as u64) as u32);
    }
    let state = match perf.clone().generate_state() {
        Ok(st) => st,
        Err(e) => return fail(s.id, format!("{e}")),
    };
    let eff_miss = match perf.calculate() {
        Ok(p) => p.effective_miss_count,
        Err(e) => return fail(s.id, format!("{e}")),
    };

    // skill: lambda(f) = C / f^BETA = target  ->  f = (C / target)^(1/BETA)
    let mut skill_pp = 0.0;
    let mut consistency = 1.0;
    let (mut aim_pp, mut speed_pp, mut reading_pp, mut fl_pp) = (0.0, 0.0, 0.0, 0.0);
    if d.c > 0.0 && d.skills > 0.0 {
        let f_ref = (d.skills * SK_REF_OBJECTS / std::f64::consts::LN_2).powf(1.0 / SK_BETA);
        let c = if v2 { d.c_capped } else { d.c };
        let k = (c / sk_target(eff_miss)).powf(1.0 / SK_BETA) / f_ref;
        if v2 && d.objects > 0.0 {
            // the miss model alone treats misses as if they all happened on the hardest
            // parts, which made missing half of a hard map almost free (v1)
            let played = (1.0 - eff_miss / d.objects).clamp(0.0, 1.0);
            consistency = played.powf(SK_PLAYED_EXP) / (1.0 + eff_miss / SK_MISS_SCALE);
        }
        aim_pp = sk_base(a.aim * k);
        speed_pp = sk_base(a.speed * k);
        reading_pp = sk_base(a.reading * k);
        if m & 1024 != 0 {
            fl_pp = sk_base_fl(a.flashlight * k);
        }
        let norm = if v2 { SK_SKILL_NORM_V2 } else { SK_SKILL_NORM };
        skill_pp = sk_norm(norm, &[aim_pp, speed_pp, reading_pp, fl_pp]);
    }

    // accuracy: timing spread on circles
    let h = &state.hitresults;
    let mut acc_pp = 0.0;
    if let Some(dev) = sk_deviation(a.n_circles, h.n100, h.n50, h.misses, a.great_hit_window) {
        let length = (a.n_circles as f64 / 1000.0).powf(0.3).min(1.15);
        acc_pp = SK_ACC_K * dev.powf(-SK_ACC_EXP) * length;
        if m & 8 != 0 {
            acc_pp *= 1.08;
        }
        if m & 1024 != 0 {
            acc_pp *= 1.02;
        }
    }

    let mult = if v2 { SK_MULT_V2 * consistency } else { SK_MULT };
    let mut pp = sk_norm(SK_TOTAL_NORM, &[skill_pp, acc_pp]) * mult;
    if m & 1 != 0 {
        pp *= 0.9; // NF
    }
    if m & 4096 != 0 {
        pp *= 0.95; // SO
    }

    // parts on the same scale as the total (they are combined with norms, so they do not add up)
    let mut o = out(s.id, pp, a.stars);
    o.max_combo = a.max_combo;
    o.aim = clean(aim_pp * mult);
    o.speed = clean(speed_pp * mult);
    o.reading = clean(reading_pp * mult);
    o.fl = clean(fl_pp * mult);
    o.acc = clean(acc_pp * mult);
    o
}

fn calc_skill_map(map: &rosu_pp_next::Beatmap, scores: &[&ScoreInput], v2: bool) -> Vec<ScoreOutput> {
    // difficulty and strains once per mod combination
    let mut cache: HashMap<u32, Result<SkMapDiff, String>> = HashMap::new();
    scores
        .iter()
        .map(|s| {
            let key = mods_of(s);
            let id = s.id;
            let entry = cache.entry(key).or_insert_with(|| {
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sk_difficulty(map, key))) {
                    Ok(r) => r,
                    Err(_) => Err("calculator error".into()),
                }
            });
            match entry {
                Ok(d) => guard(id, || calc_skill(d, s, v2)),
                Err(e) => fail(id, e.clone()),
            }
        })
        .collect()
}

// ---------- older eras (osu!std only) ----------

fn calc_era(variant: &str, map: &rosu_pp::Beatmap, s: &ScoreInput) -> ScoreOutput {
    use rosu_pp_older as o;
    if s.mode != 0 {
        return fail(s.id, "this variant supports osu!std only".into());
    }
    let a = osu_acc(s);
    let m = mods_of(s);
    let combo = s.combo.unwrap_or(0);
    let n300 = s.n300.unwrap_or(0);
    macro_rules! old {
        ($module:ident, $acc:expr) => {{
            let r = o::$module::OsuPP::new(map)
                .mods(m).combo(combo).n300(n300).n100(s.n100)
                .n50(s.n50).misses(s.nmiss).accuracy($acc).calculate();
            let mut x = out(s.id, r.pp as f64, r.difficulty.stars as f64);
            x.aim = clean(r.pp_aim as f64);
            x.speed = clean(r.pp_speed as f64);
            x.acc = clean(r.pp_acc as f64);
            x
        }};
    }
    match variant {
        "osu_2014_may" => old!(osu_2014_may, a as f32),
        "osu_2014_jul" => old!(osu_2014_july, a as f32),
        "osu_2015_feb" => old!(osu_2015_february, a as f32),
        "osu_2015_apr" => old!(osu_2015_april, a as f32),
        "osu_2018" => old!(osu_2018, a as f32),
        "osu_2019" => old!(osu_2019, a as f32),
        "osu_2021_jan" => old!(osu_2021_january, a as f32),
        "osu_2021_jul" => old!(osu_2021_july, a as f32),
        "osu_2021_nov" => old!(osu_2021_november, a),
        "osu_2022" => {
            let r = o::osu_2022::OsuPP::new(map)
                .mods(m).combo(combo).n300(n300).n100(s.n100)
                .n50(s.n50).misses(s.nmiss).calculate();
            let mut x = out(s.id, r.pp, r.difficulty.stars);
            x.aim = clean(r.pp_aim);
            x.speed = clean(r.pp_speed);
            x.acc = clean(r.pp_acc);
            x.fl = clean(r.pp_flashlight);
            x
        }
        "osu_2024" => {
            let r = o::osu_2024::OsuPP::new(map)
                .mods(m).lazer(false).combo(combo).n300(n300).n100(s.n100)
                .n50(s.n50).misses(s.nmiss).calculate();
            let mut x = out(s.id, r.pp, r.difficulty.stars);
            x.aim = clean(r.pp_aim);
            x.speed = clean(r.pp_speed);
            x.acc = clean(r.pp_acc);
            x.fl = clean(r.pp_flashlight);
            x
        }
        "osu_2025_03" => match o::osu_2025::OsuPP::new(map)
            .mods(m).lazer(false).combo(combo).n300(n300).n100(s.n100)
            .n50(s.n50).misses(s.nmiss).calculate()
        {
            Ok(r) => {
                let mut x = out(s.id, r.pp, r.difficulty.stars);
                x.aim = clean(r.pp_aim);
                x.speed = clean(r.pp_speed);
                x.acc = clean(r.pp_acc);
                x.fl = clean(r.pp_flashlight);
                x
            }
            Err(e) => fail(s.id, format!("{e}")),
        },
        other => fail(s.id, format!("unknown variant {other}")),
    }
}

/// Calculates one score; if the library panics (e.g. a broken map) it returns an error instead of stopping everything.
fn guard(id: i64, f: impl FnOnce() -> ScoreOutput) -> ScoreOutput {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(o) => o,
        Err(e) => {
            let msg = e.downcast_ref::<&str>().map(|s| s.to_string())
                .or_else(|| e.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown error".into());
            fail(id, format!("calculator error: {msg}"))
        }
    }
}
// ---------- one map, all of its scores ----------

fn calc_map(variant: &str, path: &str, scores: &[&ScoreInput]) -> Vec<ScoreOutput> {
    let all_fail = |msg: String| scores.iter().map(|s| fail(s.id, msg.clone())).collect::<Vec<_>>();
    match variant {
        "tsg" => match akatsuki_pp::Beatmap::from_path(path) {
            Ok(map) => scores.iter().map(|s| guard(s.id, || calc_tsg(&map, s))).collect(),
            Err(e) => all_fail(format!("map: {e}")),
        },
        "osu_2026_07" => match rosu_pp_next::Beatmap::from_path(path) {
            Ok(map) => scores.iter().map(|s| guard(s.id, || calc_rosu_next(&map, s))).collect(),
            Err(e) => all_fail(format!("map: {e}")),
        },
        "skill" | "skill_v2" => match rosu_pp_next::Beatmap::from_path(path) {
            Ok(map) => calc_skill_map(&map, scores, variant == "skill_v2"),
            Err(e) => all_fail(format!("map: {e}")),
        },
        _ => match rosu_pp::Beatmap::from_path(path) {
            Ok(map) => {
                if variant == "osu_2025_10" {
                    scores.iter().map(|s| guard(s.id, || calc_rosu4(&map, s))).collect()
                } else {
                    scores.iter().map(|s| guard(s.id, || calc_era(variant, &map, s))).collect()
                }
            }
            Err(e) => all_fail(format!("map: {e}")),
        },
    }
}

fn main() {
    // a panic in the library is caught in guard(); keep stderr clean
    std::panic::set_hook(Box::new(|_| {}));
    if std::env::args().any(|a| a == "--variants") {
        let list: Vec<_> = VARIANTS
            .iter()
            .map(|(id, modes, info)| serde_json::json!({"id": id, "modes": modes, "info": info}))
            .collect();
        println!("{}", serde_json::to_string(&list).unwrap());
        return;
    }

    let mut buf = String::new();
    io::stdin().read_to_string(&mut buf).expect("stdin");
    let input: Input = match serde_json::from_str(&buf) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("JSON error: {e}");
            std::process::exit(1);
        }
    };
    let variant = input.variant.as_str();
    let Some((_, modes, _)) = VARIANTS.iter().find(|(id, _, _)| *id == variant) else {
        eprintln!("unknown variant: {variant}");
        std::process::exit(2);
    };

    // grouped by map: every .osu file is parsed once
    let mut by_map: HashMap<&str, Vec<&ScoreInput>> = HashMap::new();
    for s in &input.scores {
        by_map.entry(s.map.as_str()).or_default().push(s);
    }
    let groups: Vec<_> = by_map.into_iter().collect();

    let results: Vec<ScoreOutput> = groups
        .par_iter()
        .flat_map_iter(|(path, scores)| {
            let (ok, bad): (Vec<&ScoreInput>, Vec<&ScoreInput>) =
                scores.iter().partition(|s| modes.contains(&s.mode));
            let mut v = calc_map(variant, path, &ok);
            v.extend(bad.iter().map(|s| fail(s.id, "mode not supported by this variant".into())));
            v
        })
        .collect();

    // back to the input order
    let mut by_id: HashMap<i64, ScoreOutput> = results.into_iter().map(|r| (r.id, r)).collect();
    let ordered: Vec<ScoreOutput> = input
        .scores
        .iter()
        .map(|s| by_id.remove(&s.id).unwrap_or_else(|| fail(s.id, "no result".into())))
        .collect();
    println!("{}", serde_json::to_string(&ordered).unwrap());
}
