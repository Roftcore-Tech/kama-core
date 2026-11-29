//! [ÖLÇÜM REJİMİ · tohum anahtarları] Deterministik düzeneklerin tohum kümesi ortam değişkeninden
//! YALNIZ OKUNUR (betik verir; `set_var` yok).
//!
//! Anahtarlar: `KAMA_SLS_SEEDS` (`starved_line_sim`), `KAMA_ABRL_SEEDS`
//! (`ack_bitmap_return_loss`), `KAMA_SBS_SEEDS` (`start_budget_sim`). Biçim: `a..b` / `a..=b` /
//! `a-b` (kapalı aralık) ya da virgüllü liste (`1,2,7`); boş ya da tanımsız → yalnız varsayılan.
//!
//! Kural (R3): tohum başı mevcut assert'ler YALNIZ testin varsayılan aralığında kalır. Ortam
//! değişkeninin eklediği tohumlar (varsayılan aralığın dışındakiler) rapor satırıdır:
//! `TOHUM-SATIRI test=<ad> tohum=<n> kume=ek sonuc=GECTI|KALDI [neden]`. Ortam değişkeni yokken
//! var olan testlerin yolu ve çıktısı bayt aynıdır (ek tohum yok, ek satır yok).

use std::ops::RangeInclusive;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Bir tohum kümesinin en çok eleman sayısı (SR-AUDIT-001; 11..20 doğrulama kümesi dahil her
/// kampanyanın üstünde).
pub const SEED_LIST_CAP: usize = 64;

/// Ortam değişkeninin verdiği tohumlar (sıralı, tekil); tanımsız ya da boşsa `None`. Bozuk
/// biçim test yapılandırma hatasıdır (panik, açık iletiyle).
pub fn env_seeds(var: &str) -> Option<Vec<u64>> {
    let raw = std::env::var(var).ok()?;
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    Some(parse_seeds(raw).unwrap_or_else(|e| panic!("{var}={raw:?}: {e}")))
}

/// Biçim çözümü (ayrı işlev: birim testi ortamı değiştirmeden sınar).
pub fn parse_seeds(raw: &str) -> Result<Vec<u64>, String> {
    let num = |s: &str| {
        s.trim()
            .parse::<u64>()
            .map_err(|_| format!("tohum sayı değil: {s:?}"))
    };
    let mut out = Vec::new();
    for part in raw.split(',') {
        let part = part.trim();
        let range = part
            .split_once("..=")
            .or_else(|| part.split_once(".."))
            .or_else(|| part.split_once('-'));
        match range {
            Some((a, b)) => {
                let (a, b) = (num(a)?, num(b)?);
                if a > b {
                    return Err(format!("ters aralık: {part:?}"));
                }
                if b - a >= SEED_LIST_CAP as u64 {
                    return Err(format!("aralık tavanı ({SEED_LIST_CAP}) aşıldı: {part:?}"));
                }
                out.extend(a..=b);
            }
            None => out.push(num(part)?),
        }
        if out.len() > SEED_LIST_CAP {
            return Err(format!("tohum tavanı ({SEED_LIST_CAP}) aşıldı"));
        }
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// Ortam değişkeninin verdiği, varsayılan aralığın DIŞINDAKİ tohumlar (rapor kipi); tanımsızsa boş.
pub fn extra_seeds(var: &str, default: RangeInclusive<u64>) -> Vec<u64> {
    env_seeds(var)
        .unwrap_or_default()
        .into_iter()
        .filter(|s| !default.contains(s))
        .collect()
}

/// Varsayılan aralık + ek tohumlar, sırayla: `(tohum, ek_mi)`.
pub fn all_seeds(var: &str, default: RangeInclusive<u64>) -> Vec<(u64, bool)> {
    let mut v: Vec<(u64, bool)> = default.clone().map(|s| (s, false)).collect();
    v.extend(extra_seeds(var, default).into_iter().map(|s| (s, true)));
    v
}

/// Ek tohumun rapor satırı.
pub fn report_line(test: &str, seed: u64, ok: bool, why: &str) {
    println!(
        "TOHUM-SATIRI test={test} tohum={seed} kume=ek sonuc={}{}{}",
        if ok { "GECTI" } else { "KALDI" },
        if why.is_empty() { "" } else { " neden=" },
        why.replace('\n', " | ")
    );
}

/// Ek tohum için tohum başı gövdeyi assert'siz koşar: gövdenin paniği yakalanır ve rapor
/// satırına çevrilir (varsayılan aralığın tohumları bu işlevden GEÇMEZ; orada assert aynen).
pub fn report_seed(test: &str, seed: u64, body: impl FnOnce()) {
    let r = catch_unwind(AssertUnwindSafe(body));
    let why = match &r {
        Ok(()) => String::new(),
        Err(p) => p
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_string()))
            .unwrap_or_else(|| "panik".to_string()),
    };
    report_line(test, seed, r.is_ok(), &why);
}
