//! MUTATION-GÜDÜMLÜ — `receiver.rs` ACK üretimi, kota ve gap tespiti.
//!
//! **Kaynak:** `cargo mutants -p adaptive-transport --timeout 90 --jobs 4`
//! [ÖLÇÜLDÜ] `505 mutants tested in 49m: 53 missed` — 19'u `receiver.rs`'te, tek dosyadaki
//! en büyük küme.
//!
//! **Kök sebep:** Depoda alıcı tarafını süren tek test `tv_rx.rs` (golden vektör). ACK
//! ÜRETİM POLİTİKASI — frequency tetiği, cadence tabanı, epizot kotası, gap tespiti —
//! hiç assert edilmemiş. Bu, dönüş yolunun (`p5_revpath`) davranışını belirleyen katman:
//! ACK çok seyrek üretilirse sender ack-açlığına düşer ve emergency'ye geçer; çok sık
//! üretilirse zaten dar olan dönüş bandı boğulur.
//!
//! **[ÖLÇÜLDÜ] Referans davranış** (bu dosyanın dayandığı ölçümler):
//! ```text
//! Sıralı varış:      her 2. DATA bir ACK tetikler (seq 1,3,5 → ack)
//! Gap sonrası timer: +1000 ms'de ACK YOK, +5000 ms'de ACK VAR (cadence tabanı arada)
//! set_quota_r(0):    quota_burn 0 kalır;  set_quota_r(4/8): burn oluşur
//! ```
//!
//! **Kapsam dışı (açıkça) — [ÖLÇÜLDÜ] gerekçelerle:**
//!
//!   `episode_baseline` (337/338/344, 4) ve `push_gap` (353): private; yalnız kota kararları
//!   üzerinden dolaylı gözlemleniyor. Medyan penceresini (EPISODE_WINDOW=3) dışarıdan
//!   deterministik doldurmak ayrı bir harness işi.
//!
//!   `has_gap` (401, `-` → `+`): İlk yazımda "kesintisiz alımda epizot açılmaz" varsayımıyla
//!   test yazdım; ÖLÇÜM ÇÜRÜTTÜ. [KOD] "Oturum-ilk epizot new()+ilk-varışta açılır" — tek
//!   datagramlık senaryoda bile `episode_count=1`. Yani epizot sayacı gap tespitinin
//!   göstergesi DEĞİL; `has_gap`'in etkisi başka bir yoldan gözlemlenmeli.
//!
//!   `set_quota_r`'ın açık-epizot hizalaması (363, 3 mutant): epizot açıldıktan SONRA R'yi
//!   değiştirmek ölçülebilir fark üretmiyor — [ÖLÇÜLDÜ] R=1/4/8/16 dördü de `quota_burn=3`
//!   veriyor, çünkü timer emisyonları kotayla değil CADENCE ile sınırlanıyor. Aşağıdaki
//!   `quota_zero_disables_episode_credit` yalnız R=0 kolunu kapatır.
//!
//! [BEKLİYOR — Abkarada] Bu üç grup için gözlemlenebilirlik mi eksik, yoksa kod mu ölü?
//!
//! Koş: `cargo test -p adaptive-transport --test receiver_ack_policy`

use adaptive_transport::ack::AckFrame;
use adaptive_transport::receiver::{Receiver, RxDatagram, RxKind, BITMAP_REPEAT};

const MS: u64 = 1_000_000;

fn dg(seq: u64) -> RxDatagram {
    RxDatagram {
        seq,
        unit_id: seq,
        kind: RxKind::Data,
    }
}

/// Sıralı `n` datagram besler; (alıcı, son-zaman, üretilen-ACK-sayısı) döner.
fn feed(n: u64) -> (Receiver, u64, usize) {
    let mut r = Receiver::default();
    let mut t = 0u64;
    let mut acks = 0usize;
    for seq in 0..n {
        t += 10 * MS;
        if r.on_datagram(dg(seq), t).ack.is_some() {
            acks += 1;
        }
    }
    (r, t, acks)
}

// ════════════════════════════════════════════════════════════════════════════
// Frequency tetiği
// ════════════════════════════════════════════════════════════════════════════

/// MUTANT `receiver.rs:208:28` — `on_datagram` içindeki DATA-sayacı karşılaştırması `>` → `>=`.
#[test]
fn ack_frequency_trigger_fires_every_second_data() {
    // §2.1 ACK-tetik: DATA sayacı ACK_FREQ'e ulaşınca ACK üretilir. [ÖLÇÜLDÜ] ACK_FREQ=2 —
    // seq 1, 3, 5 ACK üretir; 0, 2, 4 üretmez.
    //
    // Bir off-by-one ACK'i her pakette (dönüş bandı boğulur) ya da her üçüncüde (sender
    // ack-açlığına yaklaşır) üretir. İkisi de `p5_revpath` davranışını doğrudan değiştirir.
    let mut r = Receiver::default();
    let mut t = 0u64;
    let mut pattern = Vec::new();
    for seq in 0..6u64 {
        t += 10 * MS;
        pattern.push(r.on_datagram(dg(seq), t).ack.is_some());
    }
    assert_eq!(
        pattern,
        vec![false, true, false, true, false, true],
        "ACK frequency deseni değişti — tetik eşiği kaymış olabilir"
    );
}

#[test]
fn every_datagram_is_delivered_regardless_of_ack_emission() {
    // ACK üretimi ile TESLİM ayrı yollardır. Frequency mutantı teslimi etkilememeli;
    // etkiliyorsa katman karışmış demektir.
    let mut r = Receiver::default();
    let mut t = 0u64;
    let mut delivered = 0usize;
    for seq in 0..6u64 {
        t += 10 * MS;
        delivered += r.on_datagram(dg(seq), t).delivered.len();
    }
    assert_eq!(delivered, 6, "her DATA bir birim teslim etmeli");
    assert_eq!(r.received_count(), 6);
}

// ════════════════════════════════════════════════════════════════════════════
// Cadence tabanı — on_ack_timer
// ════════════════════════════════════════════════════════════════════════════

/// MUTANT `receiver.rs:300:20` (`elapsed < cadence_eff` → `<=`),
/// `303:24` (`cadence_eff < ACK_CADENCE_FLOOR_NS` → `<=`).
#[test]
fn ack_cadence_floor_brackets_the_timer_emission() {
    // §3.3-E MİNİMAL-TABAN: kota tükendiğinde ACK'ler statik bir cadence tabanına düşer.
    // [ÖLÇÜLDÜ] gap sonrası +1000 ms'de ACK YOK, +5000 ms'de ACK VAR — taban arada.
    //
    // Bu iki nokta tabanı KUŞATIR: taban aşağı kayarsa 1000 ms'de ACK çıkar (dönüş bandı
    // israfı), yukarı kayarsa 5000 ms'de bile çıkmaz (sender ack-açlığı → emergency).
    let mk = || {
        let mut r = Receiver::default();
        let mut t = 0u64;
        for seq in 0..3u64 {
            t += 10 * MS;
            r.on_datagram(dg(seq), t);
        }
        t += 6 * MS;
        r.on_datagram(dg(9), t); // gap aç
        (r, t)
    };

    for early in [1u64, 10, 50, 100, 500, 1000] {
        let (mut r, t) = mk();
        assert!(
            r.on_ack_timer(t + early * MS).is_none(),
            "+{early} ms'de ACK üretildi — cadence tabanı aşağı kaymış olabilir"
        );
    }
    let (mut r, t) = mk();
    assert!(
        r.on_ack_timer(t + 5000 * MS).is_some(),
        "+5000 ms'de ACK üretilmedi — cadence tabanı yukarı kaymış olabilir"
    );
}

#[test]
fn timer_without_any_arrival_emits_nothing() {
    // Vakumsuzluk + fail-safe: hiç veri gelmemişken timer ACK üretmemeli. Aksi hâlde
    // sessiz oturumlarda boş ACK seli oluşur.
    let mut r = Receiver::default();
    for k in 1..10u64 {
        assert!(
            r.on_ack_timer(k * 1000 * MS).is_none(),
            "varış yokken ACK üretildi (t={k}s)"
        );
    }
}

// ════════════════════════════════════════════════════════════════════════════
// Epizot kotası
// ════════════════════════════════════════════════════════════════════════════

/// MUTANT `receiver.rs:363:23` — `set_quota_r` içindeki `if self.quota > 0` → `==`/`<`/`>=`.
#[test]
fn quota_zero_disables_episode_credit() {
    // [r3 §2] Kota, bir epizotta kaç dekorele ACK kopyası gönderileceğini belirler —
    // dönüş yolu kayıplıysa kurtarıcı, temizse israf. R=0 kotayı tamamen kapatmalı.
    // [ÖLÇÜLDÜ] R=0 → quota_burn 0; R=4/8 → burn oluşur.
    let run = |r_val: u32| {
        let mut r = Receiver::default();
        r.set_quota_r(r_val);
        let mut t = 0u64;
        for seq in [0u64, 1, 5, 6, 7, 20] {
            t += 10 * MS;
            r.on_datagram(dg(seq), t);
        }
        for k in 1..8u64 {
            r.on_ack_timer(t + k * 100 * MS);
        }
        r.diag_return_supply()
    };

    let (_ep0, burn0, _acc0, _emit0) = run(0);
    assert_eq!(burn0, 0, "R=0 iken kota yakıldı — kota kapatılmıyor");

    let (_ep4, burn4, _acc4, _emit4) = run(4);
    assert!(burn4 > 0, "R=4 iken kota hiç yakılmadı — kota açılmıyor");
}

// ════════════════════════════════════════════════════════════════════════════
// Seq muhasebesi
// ════════════════════════════════════════════════════════════════════════════

/// MUTANT `receiver.rs:389:20` — `record_seq` içindeki `seq > self.largest_seq` → `>=`.
#[test]
fn largest_seq_advances_only_on_strictly_higher_arrivals() {
    // `largest_seq` ack_delay ölçümünün çapasıdır (`largest_recv_ns` onunla güncellenir).
    // `>=` olsaydı AYNI seq'in tekrarı da zaman damgasını tazeler ve ack_delay olduğundan
    // küçük ölçülür — sender'ın RTT tahmini sistematik olarak sapar.
    let mut r = Receiver::default();
    let mut t = 0u64;

    t += 10 * MS;
    r.on_datagram(dg(5), t);
    assert_eq!(r.largest_seq(), Some(5));

    // Daha DÜŞÜK seq largest'ı değiştirmemeli.
    t += 10 * MS;
    r.on_datagram(dg(2), t);
    assert_eq!(r.largest_seq(), Some(5), "düşük seq largest'ı geriletti");

    // AYNI seq largest'ı değiştirmemeli ve sayımı artırmamalı.
    let before = r.received_count();
    t += 10 * MS;
    r.on_datagram(dg(5), t);
    assert_eq!(r.largest_seq(), Some(5));
    assert_eq!(before, r.received_count(), "tekrar eden seq sayıldı");

    // Kesin YÜKSEK seq ilerletmeli.
    t += 10 * MS;
    r.on_datagram(dg(9), t);
    assert_eq!(r.largest_seq(), Some(9));
}

// ════════════════════════════════════════════════════════════════════════════
// Vakumsuzluk
// ════════════════════════════════════════════════════════════════════════════

#[test]
fn baseline_scenario_actually_emits_acks() {
    // Bu dosyadaki testlerin çoğu "ACK üretildi mi" sorusuna dayanıyor. Alıcı hiç ACK
    // üretmese hepsi yanlış nedenle yeşil kalabilirdi.
    let (r, _t, acks) = feed(6);
    assert_eq!(acks, 3, "6 sıralı datagramda 3 ACK bekleniyordu");
    assert_eq!(r.received_count(), 6);
    let (_ep, _burn, _acc, emit_total) = r.diag_return_supply();
    assert!(emit_total > 0, "hiç ACK emisyonu kaydedilmedi");
}

// ════════════════════════════════════════════════════════════════════════════
// [S0] Bitmap ACK tabanı `largest`'ı aşınca çerçeve kurulmaz (ACK ertelenir)
// ════════════════════════════════════════════════════════════════════════════
//
// Geri bildirimi aç alıcıda (port motoru, dönüş bütçesi ≤ tipik ACK tel boyu, bitmap açık)
// çerçevenin tabanı ya son çıkan ACK'in `largest`'ı + 1 (alarm ACK'i) ya da `BITMAP_REPEAT`
// önceki ACK'in `largest`'ı + 1'dir. Son ACK'ten beri `largest` ilerlemediyse taban `largest + 1`
// olur ve `BTreeSet::range(taban..largest)` panikler. Üç tetik gerçek `Receiver` API'siyle kurulur:
// (a) yinelenen datagram yükseliş alarmını kurar, (b) sırasız dolgu yükseliş alarmını kurar,
// (c) alarm dışı dalda iki ardışık ACK aynı `largest`'la çıkmıştır. Düzeltme: çerçeve kurulmaz,
// ACK `largest` ilerleyince çıkar; alarm ve bekleyen bilgi korunur.
//
// [S0b] Eşit `largest`'lı ACK geçmişe yazılmaz: (c) gerçek API ile artık kurulmaz (planlı taban
// iki önceki FARKLI largest + 1 ≤ largest). (c) testi S0b kuralını sınar; erteleme döngüsü
// testi alarm dalının ertelemesiyle (tetik (b)) kurulur.

const SEC: u64 = 1_000_000_000;
/// Datagram gövdesi (B; varış hızı ve çift ölçüsü için, `ack_alarm_interval.rs` ile aynı).
const BODY: u64 = 1_000;
/// Ürün profilinin dönüş hattı (B/s): %25 bütçe 15 B/s ≤ tipik ACK tel boyu → bitmap alıcısı.
const RETURN_BPS: u64 = 62;
/// İleri hat ritmi: 1 000 B / 80 ms = 12 500 B/s.
const OLD_GAP: u64 = 80 * MS;
/// Yarılanmış hat ritmi: 1 000 B / 160 ms = 6 250 B/s (daralma alarmını kurar).
const NEW_GAP: u64 = 160 * MS;
/// Hattın yarılandığı an.
const DROP_AT: u64 = 30 * SEC;
/// Çalışma zamanının ACK zamanlayıcı adımı (client-core `ACK_TICK`, 20 ms).
const TICK: u64 = 20 * MS;
/// Senaryo sınırı: bu süreyi aşan döngü kurulum hatasıdır.
const RUN_LIMIT: u64 = 120 * SEC;

fn bitmap_rx() -> Receiver {
    let mut r = Receiver::with_cc_port();
    r.set_return_bandwidth(Some(RETURN_BPS));
    r.set_ack_bitmap(true);
    r
}

/// Varış (boy verilerek) + aynı anda zamanlayıcı; çıkan ACK'ler.
fn arrive(r: &mut Receiver, seq: u64, t: u64) -> Vec<AckFrame> {
    r.set_next_datagram_bytes(BODY);
    let mut out: Vec<AckFrame> = r.on_datagram(dg(seq), t).ack.into_iter().collect();
    out.extend(r.on_ack_timer(t));
    out
}

fn largest_of(f: &AckFrame) -> u64 {
    u64::from(f.largest_seq)
}

/// Çerçevenin kanıt aralığının alt ucu (taban).
fn base_of(f: &AckFrame) -> u64 {
    f.evidence_span_full(largest_of(f) + 1)
        .expect("bitmap çerçevesi")
        .0
}

/// Her beşte biri hatta düşer (dolgu tetiği için delik bırakır).
fn lost(seq: u64) -> bool {
    seq % 5 == 4
}

/// Daralma alarmından sonra en az bir ACK daha çıkana dek akış; son ACK'in çıktığı varışta durur
/// (`largest` = son çıkan ACK'in `largest`'ı). Dönüş: (alıcı, an, largest, delikler).
fn until_post_alarm_ack() -> (Receiver, u64, u64, Vec<u64>) {
    let mut r = bitmap_rx();
    let mut t = SEC;
    let mut seq = 0u64;
    let mut holes = Vec::new();
    let mut acks_after_alarm = 0u32;
    loop {
        assert!(t < RUN_LIMIT, "daralma alarmından sonra ACK çıkmadı");
        if lost(seq) {
            holes.push(seq);
        } else {
            let out = arrive(&mut r, seq, t);
            for f in &out {
                assert!(f.bitmap.is_some(), "bitmap yolu kurulmadı");
            }
            if !out.is_empty() && r.diag_drop_alarms() >= 1 {
                acks_after_alarm += 1;
                if acks_after_alarm >= 2 {
                    assert_eq!(largest_of(out.last().expect("ACK")), seq);
                    assert_eq!(r.diag_rise_alarms(), 0, "yükseliş alarmı erken");
                    return (r, t, seq, holes);
                }
            }
        }
        seq += 1;
        t += if t >= DROP_AT { NEW_GAP } else { OLD_GAP };
    }
}

/// Ertelemeden sonra `gap` ritminde yeni seq'ler (ilerleyen varış) ve aralarda zamanlayıcı: ilk
/// çıkan ACK, o ana dek verilen varış sayısı ve an.
fn first_ack_after_progress(
    r: &mut Receiver,
    mut t: u64,
    from_seq: u64,
    gap: u64,
) -> (AckFrame, u64, u64) {
    let mut seq = from_seq;
    let mut arrivals = 0u64;
    let mut next_arrival = t;
    loop {
        assert!(t < RUN_LIMIT, "ilerlemeden sonra ACK çıkmadı");
        if t >= next_arrival {
            arrivals += 1;
            let mut out = arrive(r, seq, t);
            seq += 1;
            next_arrival = t + gap;
            if let Some(f) = out.pop() {
                assert!(out.is_empty(), "tek varışta iki ACK");
                return (f, arrivals, t);
            }
        } else if let Some(f) = r.on_ack_timer(t) {
            return (f, arrivals, t);
        }
        t += TICK;
    }
}

/// Tetik (a): son ACK'ten sonra `largest` ilerlemeden iki yinelenen datagram yükseliş alarmını
/// kurar (çift ölçüsü 12 500 B/s ≥ 1,25 × 6 250). Dup yolu ACK'i zorlar; alarm tabanı
/// `largest + 1`. Düzeltmeyle: panik yok, ACK yok, alarm sonraki ilerleyen ACK'e taşınır
/// (taban son ACK'in `largest`'ı + 1 — alarm ACK'inin kuralı, alarm dışı ACK'te taban daha geride).
#[test]
fn s0_a_duplicate_with_rise_alarm_defers_without_panic() {
    let (mut r, mut t, l, _holes) = until_post_alarm_ack();
    let rx_before = r.received_count();
    let deferred_before = r.diag_ack_no_progress_deferred();
    let mut budget_at_alarm = None;
    for _ in 0..2 {
        t += OLD_GAP;
        let budget = r.diag_ack_budget_deferred();
        let out = arrive(&mut r, l, t);
        assert!(out.is_empty(), "ilerlemesiz ACK çıktı: {out:?}");
        if r.diag_rise_alarms() == 1 && budget_at_alarm.is_none() {
            budget_at_alarm = Some((budget, r.diag_ack_budget_deferred()));
        }
    }
    assert_eq!(
        r.diag_rise_alarms(),
        1,
        "tetik kurulmadı: yükseliş alarmı yok"
    );
    assert_eq!(r.received_count(), rx_before, "dup sayıldı");
    let (b0, b1) = budget_at_alarm.expect("alarm varışı");
    assert_eq!(b0, b1, "alarm ertelemesi jeton yoluna girdi");
    assert!(
        r.diag_ack_no_progress_deferred() > deferred_before,
        "ilerlemesiz taban ertelemesi sayılmadı"
    );
    let (f, arrivals, at) = first_ack_after_progress(&mut r, t + NEW_GAP, l + 1, NEW_GAP);
    assert!(f.bitmap.is_some());
    assert_eq!(
        base_of(&f),
        l + 1,
        "alarm korunmadı: taban son ACK'in largest'ı + 1 değil (an {} ms, {arrivals} varış)",
        at / MS
    );
    assert!(largest_of(&f) > l);
    assert_eq!(r.diag_rise_alarms(), 1);
}

/// Tetik (b): son ACK'ten sonra iki sırasız dolgu (daha önce düşmüş seq'ler) yükseliş alarmını
/// kurar; sırasız varış ACK'i zorlar (alarm dalı). Düzeltmeyle: panik yok, ACK yok, dolgular
/// alıcıda kayıtlı, alarm sonraki ilerleyen ACK'e taşınır.
#[test]
fn s0_b_out_of_order_fill_with_rise_alarm_defers_without_panic() {
    let (mut r, mut t, l, holes) = until_post_alarm_ack();
    let rx_before = r.received_count();
    let deferred_before = r.diag_ack_no_progress_deferred();
    let fills: Vec<u64> = holes.iter().rev().take(2).rev().copied().collect();
    assert_eq!(fills.len(), 2);
    for &h in &fills {
        assert!(h < l);
        t += OLD_GAP;
        let out = arrive(&mut r, h, t);
        assert!(out.is_empty(), "ilerlemesiz ACK çıktı: {out:?}");
    }
    assert_eq!(
        r.diag_rise_alarms(),
        1,
        "tetik kurulmadı: yükseliş alarmı yok"
    );
    assert_eq!(r.largest_seq(), Some(l), "dolgu largest'ı ilerletti");
    assert_eq!(r.received_count(), rx_before + 2, "dolgu kaydedilmedi");
    assert!(
        r.diag_ack_no_progress_deferred() > deferred_before,
        "ilerlemesiz taban ertelemesi sayılmadı"
    );
    let (f, _arrivals, _at) = first_ack_after_progress(&mut r, t + NEW_GAP, l + 1, NEW_GAP);
    assert_eq!(base_of(&f), l + 1, "alarm korunmadı");
    assert!(largest_of(&f) > l);
}

/// Tetik (c) kurulumu: kayıplı akış, bitmap ACK'leri; son iki ACK'in `largest`'ları (`lp < l`)
/// arasında en az üç delik olunca son ACK'in çıktığı varışta durulur, kova dolana dek sessizlik,
/// sonra o aralıktaki bir dolgu ACK'i AYNI `largest`'la zorlar. S0b öncesi geçmiş `[L, L]` olurdu;
/// S0b'de `[lp, l]` kalır. Dönüş: (alıcı, an, lp, l, `(lp, l)` aralığında kalan delikler).
fn equal_largest_history() -> (Receiver, u64, u64, u64, Vec<u64>) {
    let mut r = bitmap_rx();
    let mut t = SEC;
    let mut seq = 0u64;
    let mut holes = Vec::new();
    let mut largests: Vec<u64> = Vec::new();
    let (lp, l) = loop {
        assert!(t < RUN_LIMIT, "iki ACK çıkmadı");
        if lost(seq) {
            holes.push(seq);
        } else {
            let out = arrive(&mut r, seq, t);
            for f in &out {
                assert!(f.bitmap.is_some(), "bitmap yolu kurulmadı");
                largests.push(largest_of(f));
            }
            if let (false, [.., lp, l]) = (out.is_empty(), &largests[..]) {
                // İki dolgu ve bir yedek için aralıkta en az üç delik gerekir; [A9] geçmiş tekrar
                // sayısı kadar dolu olmalı (taban tekrar kadar önceki ACK'ten).
                if largests.len() >= BITMAP_REPEAT
                    && holes.iter().filter(|&&h| h > *lp && h < *l).count() >= 3
                {
                    assert_eq!(*l, seq);
                    break (*lp, *l);
                }
            }
        }
        seq += 1;
        t += OLD_GAP;
    };
    let mut holes: Vec<u64> = holes.into_iter().filter(|&h| h > lp && h < l).collect();
    // [A9] Döndürülen `lp` taban referansıdır: `BITMAP_REPEAT` önceki farklı largest (taban
    // `lp + 1`); tekrar 2 iken hemen önceki ACK'in largest'ı.
    let lp = largests[largests.len() - BITMAP_REPEAT];
    // Kova tavanına dolsun (iki tam ACK; 15 B/s): sessizlik.
    t += 20 * SEC;
    let h1 = holes.pop().expect("delik");
    let out = arrive(&mut r, h1, t);
    assert_eq!(out.len(), 1, "dolgu ACK'i çıkmadı");
    let f = &out[0];
    assert_eq!(largest_of(f), l, "ikinci ACK aynı largest'la değil");
    assert_eq!(base_of(f), lp + 1, "dolgu ACK'inin tabanı");
    assert!(
        f.acked_full(l + 1).contains(&h1),
        "dolgu kendi ACK'inde bildirilmedi"
    );
    assert_eq!(
        r.diag_drop_alarms(),
        0,
        "alarm dalı (tetik c alarm dışıdır)"
    );
    (r, t, lp, l, holes)
}

/// Tetik (c) [S0b]: eşit-largest ACK'ten sonra ikinci dolgu (alarm dışı dal) S0 ertelemesine
/// düşmez (taban `lp + 1` ≤ largest); varışın çerçevesi çıkarsa taban `lp + 1` ve iki dolguyu da
/// bildirir. `largest` ilerleyince çıkan planlı ACK'in tabanı iki önceki farklı largest + 1 =
/// `lp + 1` (S0b öncesi `l + 1`): dolgular ardışık iki ACK'te görünür.
#[test]
fn s0_c_equal_largest_keeps_repeat_coverage_without_deferral() {
    let (mut r, mut t, lp, l, mut holes) = equal_largest_history();
    let rx_before = r.received_count();
    let deferred_before = r.diag_ack_no_progress_deferred();
    let h2 = holes.pop().expect("delik");
    t += OLD_GAP;
    let out = arrive(&mut r, h2, t);
    assert_eq!(r.received_count(), rx_before + 1, "dolgu kaydedilmedi");
    assert_eq!(
        r.diag_ack_no_progress_deferred(),
        deferred_before,
        "alarm dışı dalda ilerlemesiz taban ertelemesi (geçmiş [L, L])"
    );
    for f in &out {
        assert_eq!(largest_of(f), l);
        assert_eq!(base_of(f), lp + 1, "eşit-largest ACK'inin tabanı");
        assert!(
            f.acked_full(l + 1).contains(&h2),
            "ikinci dolgu bildirilmedi"
        );
    }
    assert_eq!(
        r.diag_drop_alarms(),
        0,
        "alarm dalı (tetik c alarm dışıdır)"
    );
    // Ritim aynı kalır (12 500 B/s): ilerleme daralma alarmı kurmaz, ilk ACK planlı tabanla.
    let (f, _arrivals, _at) = first_ack_after_progress(&mut r, t + OLD_GAP, l + 1, OLD_GAP);
    let largest = largest_of(&f);
    assert!(largest > l);
    assert_eq!(base_of(&f), lp + 1, "planlı taban (S0b öncesi l + 1)");
    assert!(
        f.acked_full(largest + 1).contains(&h2),
        "ikinci dolgu planlı ACK'te bildirilmedi"
    );
    assert_eq!(r.diag_drop_alarms(), 0, "ilerleme alarm kurdu");
}

/// Erteleme sırasında zamanlayıcı her adımda boş döner; `largest` ilerlemedikçe hiçbir ACK çıkmaz
/// (jeton ve öncelik yolu çalışmaz: sayaçlar değişmez); bir ilerleyen varıştan sonra ilk ACK
/// çıkar. Pencerede çıkan ACK ≤ varış + 1. [S0b] Erteleme tetik (b) ile kurulur (alarm dalı; (c)
/// gerçek API ile artık oluşmaz).
#[test]
fn s0_deferral_has_no_progressless_emission_loop() {
    let (mut r, mut t, l, holes) = until_post_alarm_ack();
    let fills: Vec<u64> = holes.iter().rev().take(2).rev().copied().collect();
    assert_eq!(fills.len(), 2);
    let mut emitted = 0usize;
    for &h in &fills {
        t += OLD_GAP;
        emitted += arrive(&mut r, h, t).len();
    }
    assert_eq!(
        r.diag_rise_alarms(),
        1,
        "tetik kurulmadı: yükseliş alarmı yok"
    );
    let budget_before = r.diag_ack_budget_deferred();
    let yield_before = r.diag_ack_yield_deferred();
    let deferred_before = r.diag_ack_no_progress_deferred();
    let until = t + 2 * SEC;
    let mut ticks = 0u64;
    while t < until {
        t += TICK;
        ticks += 1;
        emitted += usize::from(r.on_ack_timer(t).is_some());
    }
    assert_eq!(emitted, 0, "ilerlemesiz ACK");
    // Her zamanlayıcı adımı tek deneme: ertelemenin kendisi ek deneme üretmez.
    assert_eq!(r.diag_ack_no_progress_deferred() - deferred_before, ticks);
    assert_eq!(r.largest_seq(), Some(l));
    assert_eq!(
        r.diag_ack_budget_deferred(),
        budget_before,
        "jeton yolu çalıştı"
    );
    assert_eq!(
        r.diag_ack_yield_deferred(),
        yield_before,
        "öncelik yolu çalıştı"
    );
    let (f, arrivals, _at) = first_ack_after_progress(&mut r, t + TICK, l + 1, NEW_GAP);
    emitted += 1;
    assert!(largest_of(&f) > l);
    assert!(
        u64::try_from(emitted).expect("küçük") <= arrivals + 1,
        "ACK {emitted} > varış {arrivals} + 1"
    );
}

/// Göndericinin 0x15 çözücüsü `base == largest` (bitmap uzunluğu 0) çerçeveyi kabul eder:
/// gidiş-dönüş bayt-aynı, kanıt aralığı tek seq.
#[test]
fn s0_zero_span_bitmap_frame_roundtrips() {
    let l = 1_234u64;
    let f = AckFrame::bitmap_from_received(
        [l - 3, l - 1],
        l,
        l,
        0,
        7,
        adaptive_transport::ack::ARRIVAL_RATE_SENTINEL,
        adaptive_transport::ack::RX_SPAN_NONE,
        l,
    );
    let bm = f.bitmap.as_ref().expect("bitmap");
    assert!(bm.bits.is_empty(), "taban == largest: bit yok");
    let wire = f.encode();
    let back = AckFrame::decode_with_bitmap(&wire).expect("çözücü kabul etmeli");
    assert_eq!(back, f);
    assert_eq!(back.evidence_span_full(l + 1), Some((l, l)));
    assert_eq!(back.acked_full(l + 1), vec![l]);
}
