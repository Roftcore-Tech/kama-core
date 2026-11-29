//! [ÖLÇÜM REJİMİ · ön-kayıtlı karar kuralları] S1a (2026-11-29) ölçümden ÖNCE yazıldı; sonradan
//! değiştirilmez (R1). Kural seyreltilmez; bütçe aşılırsa kontrol noktası seyreltilir (R7).
//!
//! # (C) Deterministik düzenekler (`start_budget_sim`, `starved_line_sim`, `ack_bitmap_return_loss`)
//!
//! Birim = tohum. Varsayılan kampanya 10 tohum (1..=10); doğrulama kümesi 11..=20.
//! * Aday ile taban değeri EŞİT olan tohumlar dışlanır; kalan sayı `n'`.
//! * `n' <` [`SIGN_N_MIN`] → [`Hukum::KararVerilemez`]: kabul yalnız sert taban + hiçbir tohumda
//!   etki payını aşan gerileme YOKLUĞU ile.
//! * GERİLEME = birincil alanda kötüleşen tohum sayısı `≥` [`k_min`]`(n')` (tek yönlü işaret
//!   testi, α ≈ [`SIGN_ALPHA_PERMILLE`] ‰; `n' = 10` → 8). İYİLEŞME iddiası yalnız aynı eşikle.
//! * İkinci kol (alan başına p ≈ 0,38): toplam fark kötü yönde VE kötüleşen tohum
//!   `≥ ⌈0,6·n'⌉` → GERİLEME DEĞİL, "inceleme + 11..20 tohumlarıyla tekrar"; geri alma ancak iki
//!   bağımsız tohum kümesinde tutarsa.
//! * Tek tohumda etki payını aşan gerileme → "inceleme zorunlu".
//! * Hüküm yalnız adımın beklenti kaydında ölçümden ÖNCE adlandırılmış 2-3 birincil alan-hücreden
//!   verilir (çoklu kıyas).
//!
//! # (B) Ürün (`asym_product_outcome`, gerçek zamanlı)
//!
//! Zarf m3: `KAMA_ASYM_SEED ∈ {1,2,3}` × 3 tekrar, alan başına `[min, max]` (bant). Aday her
//! tohumda 2 tekrar.
//! * "Dışarıda" = adayın İKİ tekrarı da bandın aynı tarafında ve banttan `≥` bir etki payı uzakta.
//!   Pay: süre `max(0,05 s, bant genişliği)` ([`pay_duration`]); sayaç `max(1, ⌈%10 · bant üstü⌉)`
//!   ([`pay_count`]).
//! * Değişim = tohumların `≥ 2/3`'ünde aynı yönde dışarıda ([`product_change`]).
//! * Sert taban: panik; bitmeyen dosya; m3'ün bütün tekrarlarında GEÇTİ olup adayın iki tekrarında
//!   KALDI olan alan. Eşik-yakın alanda (m3 bandı eşiğin ±1 pay içinde, [`near_threshold`]) bu son
//!   madde yalnız tohumların `≥ 2/3`'ünde tetiklenirse sert tabandır.

/// İşaret testinin tek yönlü anlamlılık sınırı (binde): `P(X ≥ k | n', ½) ≤ 0,055`.
pub const SIGN_ALPHA_PERMILLE: u128 = 55;
/// İşaret kapısının en küçük etkin tohum sayısı; altında "karar verilemez" (R2).
pub const SIGN_N_MIN: usize = 6;
/// İkinci kolun aynı yön payı (binde; `⌈0,6·n'⌉`).
pub const SECOND_ARM_PERMILLE: usize = 600;
/// Ürün süre alanının en küçük etki payı (ns): ölçülen tekrarlar arası oynamanın altı anlamsız.
pub const DURATION_PAY_MIN_NS: u64 = 50_000_000;
/// Ürün sayaç alanının etki payı (bant üstünün binde değeri; en az 1).
pub const COUNT_PAY_PERMILLE: u64 = 100;

fn binom(n: u32, k: u32) -> u128 {
    (0..k).fold(1u128, |acc, i| acc * u128::from(n - i) / u128::from(i + 1))
}

/// `P(X ≥ k | n, ½) · 2ⁿ` (tam sayı).
pub fn upper_tail_count(n: u32, k: u32) -> u128 {
    (k..=n).map(|i| binom(n, i)).sum()
}

/// En küçük `k`: `P(X ≥ k | n', ½) ≤ α`. `n' <` [`SIGN_N_MIN`] → `None` (karar verilemez).
pub fn k_min(n_eff: usize) -> Option<usize> {
    if n_eff < SIGN_N_MIN {
        return None;
    }
    let n = u32::try_from(n_eff).ok()?;
    let total = 1u128 << n;
    (0..=n)
        .find(|&k| upper_tail_count(n, k) * 1000 <= SIGN_ALPHA_PERMILLE * total)
        .map(|k| k as usize)
}

/// Alanın iyi yönü.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Better {
    Lower,
    Higher,
}

/// Deterministik kıyasın hükmü.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hukum {
    Gerileme,
    Iyilesme,
    Notr,
    KararVerilemez,
}

/// Deterministik kıyasın tam çıktısı.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetVerdict {
    pub karar: Hukum,
    /// `n'` (eşit tohumlar dışlandıktan sonra).
    pub n_eff: usize,
    pub worse: usize,
    pub better: usize,
    /// İkinci kol: inceleme + 11..20 tohumlarıyla tekrar (gerileme değil).
    pub review_second_arm: bool,
    /// Tek tohumda etki payını aşan gerileme: inceleme zorunlu.
    pub review_single_seed: bool,
}

/// (C) kuralı: `pairs` = tohum başı (taban, aday); `pay` = alanın etki payı (aynı birim).
pub fn deterministic_verdict(pairs: &[(f64, f64)], better: Better, pay: f64) -> DetVerdict {
    let worse_delta = |b: f64, c: f64| match better {
        Better::Lower => c - b,
        Better::Higher => b - c,
    };
    let deltas: Vec<f64> = pairs
        .iter()
        .filter(|(b, c)| b != c)
        .map(|&(b, c)| worse_delta(b, c))
        .collect();
    let n_eff = deltas.len();
    let worse = deltas.iter().filter(|&&d| d > 0.0).count();
    let better_n = n_eff - worse;
    let total: f64 = deltas.iter().sum();
    let review_single_seed = deltas.iter().any(|&d| d > pay);
    let second_need = (n_eff * SECOND_ARM_PERMILLE).div_ceil(1000);
    let karar = match k_min(n_eff) {
        None => Hukum::KararVerilemez,
        Some(k) if worse >= k => Hukum::Gerileme,
        Some(k) if better_n >= k => Hukum::Iyilesme,
        Some(_) => Hukum::Notr,
    };
    DetVerdict {
        karar,
        n_eff,
        worse,
        better: better_n,
        review_second_arm: karar != Hukum::Gerileme
            && n_eff > 0
            && total > 0.0
            && worse >= second_need,
        review_single_seed,
    }
}

/// Ürün süre alanının etki payı (ns): `max(0,05 s, bant genişliği)`.
pub fn pay_duration(min_ns: u64, max_ns: u64) -> u64 {
    DURATION_PAY_MIN_NS.max(max_ns.saturating_sub(min_ns))
}

/// Ürün sayaç alanının etki payı: `max(1, ⌈%10 · bant üstü⌉)`.
pub fn pay_count(_min: u64, max: u64) -> u64 {
    (max * COUNT_PAY_PERMILLE).div_ceil(1000).max(1)
}

/// Bandın hangi tarafı.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Above,
    Below,
}

/// (B) "dışarıda": iki tekrar da bandın aynı tarafında ve banttan `≥ pay` uzakta.
pub fn outside(min: u64, max: u64, reps: [u64; 2], pay: u64) -> Option<Side> {
    if reps.iter().all(|&v| v >= max.saturating_add(pay)) {
        Some(Side::Above)
    } else if reps.iter().all(|&v| v.saturating_add(pay) <= min) {
        Some(Side::Below)
    } else {
        None
    }
}

/// `≥ 2/3` payı (`⌈2n/3⌉`).
pub fn two_thirds(n: usize) -> usize {
    (2 * n).div_ceil(3)
}

/// (B) değişim: tohumların `≥ 2/3`'ünde aynı yönde dışarıda.
pub fn product_change(per_seed: &[Option<Side>]) -> Option<Side> {
    let need = two_thirds(per_seed.len());
    [Side::Above, Side::Below]
        .into_iter()
        .find(|s| need > 0 && per_seed.iter().filter(|&&x| x == Some(*s)).count() >= need)
}

/// (B) eşik-yakın alan: m3 bandı eşiğin ±1 pay içine değiyor.
pub fn near_threshold(min: u64, max: u64, threshold: u64, pay: u64) -> bool {
    min <= threshold.saturating_add(pay) && max.saturating_add(pay) >= threshold
}

/// (B) sert tabanın "GEÇTİ → KALDI" maddesi: tohum başı tetik (`m3`'ün bütün tekrarlarında geçti,
/// adayın iki tekrarında kaldı) ve alanın eşik-yakınlığı.
pub fn hard_floor_field(per_seed_trigger: &[bool], near: bool) -> bool {
    let hits = per_seed_trigger.iter().filter(|&&t| t).count();
    if near {
        hits >= two_thirds(per_seed_trigger.len()) && hits > 0
    } else {
        hits > 0
    }
}

/// Kuralların birim sınaması (her düzenek değil, tek test çağırır).
pub fn self_test() {
    // k_min tablosu (ölçümden önce yazıldı).
    let table: Vec<(usize, Option<usize>)> = (4..=12).map(|n| (n, k_min(n))).collect();
    assert_eq!(
        table,
        vec![
            (4, None),
            (5, None),
            (6, Some(6)),
            (7, Some(7)),
            (8, Some(7)),
            (9, Some(8)),
            (10, Some(8)),
            (11, Some(9)),
            (12, Some(10)),
        ]
    );
    // n' = 10: P(X ≥ 8) = 56/1024 ≈ 0,0547; ikinci kol P(X ≥ 6) = 386/1024 ≈ 0,377.
    assert_eq!(upper_tail_count(10, 8), 56);
    assert_eq!(upper_tail_count(10, 6), 386);
    let pairs = |w: usize, b: usize, eq: usize| -> Vec<(f64, f64)> {
        let mut v = vec![(1.0, 2.0); w];
        v.extend(vec![(2.0, 1.0); b]);
        v.extend(vec![(1.0, 1.0); eq]);
        v
    };
    let d = deterministic_verdict(&pairs(8, 2, 0), Better::Lower, 10.0);
    assert_eq!((d.karar, d.n_eff, d.worse), (Hukum::Gerileme, 10, 8));
    let d = deterministic_verdict(&pairs(7, 3, 0), Better::Lower, 10.0);
    assert_eq!(d.karar, Hukum::Notr);
    assert!(d.review_second_arm);
    let d = deterministic_verdict(&pairs(2, 8, 0), Better::Lower, 10.0);
    assert_eq!(d.karar, Hukum::Iyilesme);
    assert!(!d.review_second_arm);
    // Eşit tohumlar dışlanır: 5 etkin → karar verilemez.
    let d = deterministic_verdict(&pairs(5, 0, 5), Better::Lower, 10.0);
    assert_eq!((d.karar, d.n_eff), (Hukum::KararVerilemez, 5));
    // Tek tohumda payı aşan gerileme.
    let d = deterministic_verdict(&[(1.0, 20.0), (2.0, 1.0)], Better::Lower, 5.0);
    assert!(d.review_single_seed);
    let d = deterministic_verdict(&[(10.0, 1.0)], Better::Higher, 5.0);
    assert!(d.review_single_seed);
    // Ürün kuralı.
    assert_eq!(pay_duration(700_000_000, 720_000_000), DURATION_PAY_MIN_NS);
    assert_eq!(pay_duration(700_000_000, 900_000_000), 200_000_000);
    assert_eq!(pay_count(30, 33), 4);
    assert_eq!(pay_count(0, 0), 1);
    let ms = 1_000_000u64;
    assert_eq!(
        outside(700 * ms, 750 * ms, [800 * ms, 810 * ms], 50 * ms),
        Some(Side::Above)
    );
    assert_eq!(
        outside(700 * ms, 750 * ms, [800 * ms, 790 * ms], 50 * ms),
        None
    );
    assert_eq!(
        outside(700 * ms, 750 * ms, [600 * ms, 650 * ms], 50 * ms),
        Some(Side::Below)
    );
    assert_eq!(
        product_change(&[Some(Side::Above), Some(Side::Above), None]),
        Some(Side::Above)
    );
    assert_eq!(
        product_change(&[Some(Side::Above), Some(Side::Below), None]),
        None
    );
    assert!(near_threshold(950 * ms, 980 * ms, 1_000 * ms, 50 * ms));
    assert!(!near_threshold(500 * ms, 700 * ms, 1_000 * ms, 200 * ms));
    assert!(hard_floor_field(&[true, false, false], false));
    assert!(!hard_floor_field(&[true, false, false], true));
    assert!(hard_floor_field(&[true, true, false], true));
}
