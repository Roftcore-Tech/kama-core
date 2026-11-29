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
//! * [S1a düzeltme · YOK] Eksik ölçüm (dosya bitmedi, ölçüt üretilmedi) alanın EN KÖTÜ değeridir
//!   ([`Better::missing`]: iyi yön düşükse `+∞`, yüksekse `−∞`). İki taraf da YOK → eşit
//!   (dışlanır); YOK'lu tohum kötü/iyi sayımına ve tek tohum payına girer, TOPLAM farka girmez
//!   (toplam yalnız iki tarafı sayısal tohumlardan). Bu madde m3 ve F2 ölçümünden SONRA yazıldı;
//!   o iki ölçümde birincil alanda YOK'lu çift yoktu (F2'de üç birincil alanda `n' = 0`), hiçbir
//!   kayıtlı hüküm değişmez. Önceki metinde anlam tanımsızdı (`+∞` ile `−∞` toplamı NaN).
//!
//! # Sürüm
//!
//! [`RULE_VERSION`]; her adımın beklenti kaydı ölçümden önce bağlı olduğu kural sürümünü yazar
//! (`kural_surumu=N`). Sürüm 1: S1a ilk yazım (YOK anlamı tanımsız). Sürüm 2 (2026-11-29): YOK
//! maddesi eklendi (yukarıda) — m3 ve F2 ölçümünden SONRA; o iki ölçümün hükmü iki sürümde aynı.
//! Altın tablonun `surum` satırı bu sabitle eşleşir (iki kopya aynı sürümü sınar).
//!
//! # Tek kaynak (R4)
//!
//! [`GOLDEN_TABLE`] (`kural_altin.txt`) kuralın altın tablosudur: [`self_test`] her satırını sınar;
//! depo dışı Python kopyası hüküm hesaplamadan önce aynı tabloyu sınar ve tutmazsa çalışmaz.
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

/// Kuralın sürümü (modül belgesi, "Sürüm"). Kural değişirse artar; değer ölçümden önce yazılır.
pub const RULE_VERSION: u64 = 2;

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

impl Better {
    /// [YOK] Eksik ölçümün değeri: alanın en kötü ucu.
    pub fn missing(self) -> f64 {
        match self {
            Better::Lower => f64::INFINITY,
            Better::Higher => f64::NEG_INFINITY,
        }
    }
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

/// (C) kuralı: `pairs` = tohum başı (taban, aday); `pay` = alanın etki payı (aynı birim). Eksik
/// ölçüm [`Better::missing`] ile verilir (modül belgesi, YOK).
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
    // [YOK] Toplam yalnız iki tarafı sayısal tohumlardan (sonsuz fark toplama girmez).
    let total: f64 = deltas.iter().filter(|d| d.is_finite()).sum();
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

/// Kuralın altın tablosu (biçim dosyanın başında).
pub const GOLDEN_TABLE: &str = include_str!("kural_altin.txt");

fn golden_side(s: &str) -> Option<Side> {
    match s {
        "UST" => Some(Side::Above),
        "ALT" => Some(Side::Below),
        "YOK" => None,
        other => panic!("altın tablo: taraf {other:?}"),
    }
}

fn golden_bool(s: &str) -> bool {
    match s {
        "1" => true,
        "0" => false,
        other => panic!("altın tablo: 0|1 bekleniyordu, {other:?}"),
    }
}

fn golden_u64(s: &str) -> u64 {
    s.parse()
        .unwrap_or_else(|e| panic!("altın tablo: sayı {s:?}: {e}"))
}

fn golden_value(s: &str, better: Better) -> f64 {
    if s == "YOK" {
        better.missing()
    } else {
        s.parse()
            .unwrap_or_else(|e| panic!("altın tablo: değer {s:?}: {e}"))
    }
}

fn golden_pairs(s: &str, better: Better) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for item in s.split(',') {
        let (pair, times) = match item.split_once('x') {
            Some((p, n)) => (p, golden_u64(n)),
            None => (item, 1),
        };
        let (b, c) = pair
            .split_once(':')
            .unwrap_or_else(|| panic!("altın tablo: çift {pair:?}"));
        for _ in 0..times {
            out.push((golden_value(b, better), golden_value(c, better)));
        }
    }
    out
}

/// [`GOLDEN_TABLE`]'ın her satırını sınar; sınanan satır sayısını verir. Tabloda tam bir
/// `surum` satırı olmalı ve [`RULE_VERSION`] ile eşleşmeli.
pub fn check_golden_table() -> usize {
    let mut checked = 0;
    let mut versions = 0;
    for (no, line) in GOLDEN_TABLE.lines().enumerate() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.is_empty() || f[0].starts_with('#') {
            continue;
        }
        let at = format!("kural_altin.txt:{}: {line}", no + 1);
        match f.as_slice() {
            ["surum", v, _tarih, _not] => {
                assert_eq!(golden_u64(v), RULE_VERSION, "{at}: kural sürümü");
                versions += 1;
            }
            ["kmin", n, k] => {
                let want = (*k != "YOK").then(|| golden_u64(k) as usize);
                assert_eq!(k_min(golden_u64(n) as usize), want, "{at}");
            }
            ["kuyruk", n, k, count] => {
                let n = u32::try_from(golden_u64(n)).expect("n");
                let k = u32::try_from(golden_u64(k)).expect("k");
                assert_eq!(
                    upper_tail_count(n, k),
                    u128::from(golden_u64(count)),
                    "{at}"
                );
            }
            ["det", dir, pay, pairs, karar, n_eff, worse, better_n, second, single] => {
                let better = match *dir {
                    "L" => Better::Lower,
                    "H" => Better::Higher,
                    other => panic!("{at}: yön {other:?}"),
                };
                let pay: f64 = pay.parse().unwrap_or_else(|e| panic!("{at}: pay: {e}"));
                let karar = match *karar {
                    "GERILEME" => Hukum::Gerileme,
                    "IYILESME" => Hukum::Iyilesme,
                    "NOTR" => Hukum::Notr,
                    "KARAR_VERILEMEZ" => Hukum::KararVerilemez,
                    other => panic!("{at}: hüküm {other:?}"),
                };
                let want = DetVerdict {
                    karar,
                    n_eff: golden_u64(n_eff) as usize,
                    worse: golden_u64(worse) as usize,
                    better: golden_u64(better_n) as usize,
                    review_second_arm: golden_bool(second),
                    review_single_seed: golden_bool(single),
                };
                assert_eq!(
                    deterministic_verdict(&golden_pairs(pairs, better), better, pay),
                    want,
                    "{at}"
                );
            }
            ["pay_s", lo, hi, want] => {
                assert_eq!(
                    pay_duration(golden_u64(lo), golden_u64(hi)),
                    golden_u64(want),
                    "{at}"
                );
            }
            ["pay_c", lo, hi, want] => {
                assert_eq!(
                    pay_count(golden_u64(lo), golden_u64(hi)),
                    golden_u64(want),
                    "{at}"
                );
            }
            ["disari", lo, hi, r1, r2, pay, want] => {
                assert_eq!(
                    outside(
                        golden_u64(lo),
                        golden_u64(hi),
                        [golden_u64(r1), golden_u64(r2)],
                        golden_u64(pay)
                    ),
                    golden_side(want),
                    "{at}"
                );
            }
            ["degisim", sides, want] => {
                let sides: Vec<Option<Side>> = sides.split(',').map(golden_side).collect();
                assert_eq!(product_change(&sides), golden_side(want), "{at}");
            }
            ["yakin", lo, hi, thr, pay, want] => {
                assert_eq!(
                    near_threshold(
                        golden_u64(lo),
                        golden_u64(hi),
                        golden_u64(thr),
                        golden_u64(pay)
                    ),
                    golden_bool(want),
                    "{at}"
                );
            }
            ["sert", triggers, near, want] => {
                let t: Vec<bool> = triggers.split(',').map(golden_bool).collect();
                assert_eq!(
                    hard_floor_field(&t, golden_bool(near)),
                    golden_bool(want),
                    "{at}"
                );
            }
            _ => panic!("{at}: tanınmayan satır"),
        }
        checked += 1;
    }
    assert_eq!(versions, 1, "altın tablo: tam bir `surum` satırı olmalı");
    checked
}

/// Kuralların birim sınaması (her düzenek değil, tek test çağırır).
pub fn self_test() {
    // [S1a düzeltme · R4] Altın tablo (Python kopyası aynı dosyayı sınar).
    let rows = check_golden_table();
    assert!(rows >= 40, "altın tablo: yalnız {rows} satır sınandı");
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
