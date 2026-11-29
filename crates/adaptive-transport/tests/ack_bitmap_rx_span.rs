//! [ACK-BITMAP · ÖLÇÜM ARALIĞI] 0x15 `rx_span` sözleşmesi: ölçüm aralığı `[span_first, largest]`,
//! `span_first` = alıcının son çıkan ACK'inin en büyüğünden sonraki ilk alınan seq (yoksa tabandan
//! sonraki ilk alınan); alan = alıcıda `ilk_varış(largest) − ilk_varış(span_first)` (256 µs, aşağı
//! yuvarlı). Kayıp, çift datagram ve tavan koşulları; gönderici aralığı çerçeveden kurar.

use adaptive_transport::ack::{AckFrame, ACK_DELAY_UNIT_US, RX_SPAN_NONE};
use adaptive_transport::receiver::{Receiver, RxDatagram, RxKind, BITMAP_REPEAT};

const MS: u64 = 1_000_000;

fn rx() -> Receiver {
    let mut r = Receiver::with_cc_port();
    r.set_return_bandwidth(Some(62));
    r.set_ack_bitmap(true);
    r
}

fn arrive(r: &mut Receiver, seq: u64, t: u64) -> Vec<AckFrame> {
    let mut out: Vec<AckFrame> = r
        .on_datagram(
            RxDatagram {
                seq,
                unit_id: seq,
                kind: RxKind::Data,
            },
            t,
        )
        .ack
        .into_iter()
        .collect();
    out.extend(r.on_ack_timer(t));
    out
}

#[test]
fn rx_span_is_the_data_arrival_time_of_the_reported_interval() {
    let mut r = rx();
    // 300 seq, her biri 80 ms arayla; her 5'te biri düşüyor; seq 40 iki kez geliyor.
    let mut arrival = std::collections::BTreeMap::new();
    let mut frames = Vec::new();
    for seq in 0..300u64 {
        let t = 1_000 * MS + seq * 80 * MS;
        if seq % 5 == 3 {
            continue;
        }
        arrival.insert(seq, t);
        frames.extend(arrive(&mut r, seq, t));
        if seq == 40 {
            frames.extend(arrive(&mut r, 40, t + 30 * MS)); // çift: ilk varış sayılır
        }
    }
    let bitmap_frames: Vec<_> = frames.iter().filter(|f| f.bitmap.is_some()).collect();
    assert!(bitmap_frames.len() >= 2, "bitmap ACK çıkmadı");
    let mut measured = 0;
    let mut prev_largest: Option<u64> = None;
    for f in bitmap_frames {
        let bytes = f.encode();
        let g = AckFrame::decode_with_bitmap(&bytes).expect("çözülür");
        let largest = u64::from(g.largest_seq);
        let (lo, hi) = g.evidence_span_full(largest + 1).expect("kanıt aralığı");
        let sf = g.span_first_full(largest + 1).expect("span_first");
        let span = g.bitmap.as_ref().expect("bitmap").rx_span;
        if span == RX_SPAN_NONE {
            prev_largest = Some(hi);
            continue;
        }
        assert!(
            sf >= lo && sf < hi,
            "span_first {sf} kanıt aralığı [{lo}, {hi}] dışında"
        );
        assert!(arrival.contains_key(&sf), "span_first {sf} alınmamış");
        if let Some(p) = prev_largest {
            assert!(
                sf > p,
                "span_first {sf} önceki ACK'in en büyüğünü ({p}) geçmiyor"
            );
            assert!(
                (p + 1..sf).all(|q| !arrival.contains_key(&q)),
                "span_first {sf} önceki ACK'ten sonraki ilk alınan seq değil"
            );
        }
        let want = (arrival[&hi] - arrival[&sf]) / (ACK_DELAY_UNIT_US * 1000);
        assert_eq!(u64::from(span), want, "aralık [{sf}, {hi}]");
        measured += 1;
        prev_largest = Some(hi);
    }
    assert!(measured >= 1, "hiç ölçüm yok");
}

#[test]
fn v2_receiver_has_no_rx_span() {
    let mut r = Receiver::with_cc_port();
    r.set_return_bandwidth(Some(62));
    let mut frames = Vec::new();
    for seq in 0..50u64 {
        frames.extend(arrive(&mut r, seq, seq * 80 * MS));
    }
    assert!(!frames.is_empty());
    assert!(frames.iter().all(|f| f.bitmap.is_none()));
}

/// Bitmap oturum ortasında (CAPS gelince) açılır: ilk bitmap ACK'lerinin M'si oturum başına uzanır.
/// Varış anları bitmap'ten önce de tutulduğu için bu ACK'ler ölçüm taşır (karşı-olgu: tutulmasaydı
/// `RX_SPAN_NONE` dönerdi ve gönderici eski cephe tahmincisinde kalırdı).
#[test]
fn rx_span_covers_arrivals_from_before_bitmap_was_enabled() {
    let mut r = Receiver::with_cc_port();
    r.set_return_bandwidth(Some(62));
    let mut t = 0u64;
    for seq in 0..20u64 {
        let _ = arrive(&mut r, seq, t);
        t += 80 * MS;
    }
    r.set_ack_bitmap(true);
    let mut first_bitmap = None;
    for seq in 20..200u64 {
        for f in arrive(&mut r, seq, t) {
            if first_bitmap.is_none() && f.bitmap.is_some() {
                first_bitmap = Some(f);
            }
        }
        t += 80 * MS;
    }
    let f = first_bitmap.expect("bitmap ACK çıkmadı");
    let largest = u64::from(f.largest_seq);
    let (lo, _) = f.evidence_span_full(largest + 1).expect("kanıt aralığı");
    assert_eq!(lo, 0, "ilk bitmap ACK'inin tabanı oturum başı");
    let span = f.bitmap.as_ref().expect("bitmap").rx_span;
    assert_ne!(span, RX_SPAN_NONE, "bitmap'ten önceki varışlar ölçümde yok");
    assert_eq!(
        u64::from(span),
        largest * 80 * MS / (ACK_DELAY_UNIT_US * 1000),
        "M = [0, {largest}]"
    );
}

/// [ALARM ACK'İ] Daralma alarmının ACK'i yalnız son çıkan ACK'ten bu yana olanı kapsar (kanıt
/// aralığının alt ucu = son ACK'in en büyüğü + 1), alarmsız ACK'ler iki ACK geriye uzanır. Alarm
/// ACK'i bu yüzden daha küçüktür ve daralmadan kısa süre sonra çıkar. Düzenek: 1 000 B gövde, 80 ms
/// arayla (12 500 B/s), 30 s'de aralık 160 ms'ye çıkar (hat yarıya iner).
#[test]
fn alarm_ack_covers_only_the_interval_since_the_last_ack() {
    let mut r = rx();
    let drop_at = 30_000 * MS;
    let mut t = 1_000 * MS;
    let mut seq = 0u64;
    let mut frames: Vec<(u64, AckFrame, u64)> = Vec::new();
    while t < 45_000 * MS {
        let alarms = r.diag_drop_alarms();
        r.set_next_datagram_bytes(1_000);
        for f in arrive(&mut r, seq, t) {
            frames.push((t, f, alarms));
        }
        seq += 1;
        t += if t < drop_at { 80 * MS } else { 160 * MS };
    }
    let bm: Vec<_> = frames
        .iter()
        .filter(|(_, f, _)| f.bitmap.is_some())
        .collect();
    assert!(r.diag_drop_alarms() >= 1, "daralma alarmı yok");
    let mut prev: Vec<u64> = Vec::new();
    let mut alarm_frames = 0;
    for (at, f, _) in &bm {
        let largest = u64::from(f.largest_seq);
        let (lo, _) = f.evidence_span_full(largest + 1).expect("kanıt");
        let wire = f.encode().len();
        let after_drop = *at >= drop_at;
        // [A9] Planlı ACK `BITMAP_REPEAT` ACK geriye uzanır; alarm ACK'i bir ACK.
        if prev.len() >= BITMAP_REPEAT {
            let one_back = prev[prev.len() - 1] + 1;
            let two_back = prev[prev.len() - BITMAP_REPEAT] + 1;
            if lo == one_back && one_back != two_back {
                alarm_frames += 1;
                assert!(after_drop, "alarm ACK'i daralmadan önce ({at})");
                assert!(
                    *at - drop_at <= 3_000 * MS,
                    "alarm ACK'i geç: +{} ms",
                    (*at - drop_at) / MS
                );
                assert!(wire < 60, "alarm ACK'i küçük değil: {wire} B");
            } else {
                assert_eq!(
                    lo, two_back,
                    "alarmsız ACK tekrar sayısı kadar ACK geriye uzanır ({at})"
                );
            }
        }
        prev.push(largest);
    }
    assert!(alarm_frames >= 1, "bir ACK geriye uzanan alarm ACK'i yok");
}

/// [PANİK] En büyük seq ilerlemeden çıkan bitmap ACK'i (sırasız ya da yinelenen varış) alıcıyı
/// çökertmez: önce ACK çıkar, sonra yalnız eski seq'ler (sırasız ve yinelenen) gelir ve bir ACK
/// daha çıkar. Düzeltme öncesi `rx_span_field` `BTreeSet::range(L+1..=L)` ile panikliyordu.
#[test]
fn ack_without_a_new_largest_does_not_panic() {
    let mut r = rx();
    let mut acks = 0usize;
    let mut t = 1_000 * MS;
    for seq in (0..120u64).filter(|s| s % 7 != 3) {
        acks += arrive(&mut r, seq, t).len();
        t += 80 * MS;
    }
    assert!(acks > 0, "ilk ACK çıktı");
    // Yeni en büyük yok: eksik eski seq'ler sırasız gelir, biri iki kez; ACK zamanlayıcısı işler.
    let before = acks;
    for (k, seq) in (0..120u64).filter(|s| s % 7 == 3).enumerate() {
        acks += arrive(&mut r, seq, t).len();
        if k % 3 == 0 {
            acks += arrive(&mut r, seq, t + MS).len();
        }
        t += 200 * MS;
    }
    t += 30_000 * MS;
    acks += r.on_ack_timer(t).into_iter().count();
    assert!(
        acks > before,
        "en büyüğü ilerlemeyen ACK de çıktı (panik olmadan)"
    );
}
