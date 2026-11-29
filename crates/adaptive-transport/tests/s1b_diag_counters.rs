//! [S1b] Teşhis sayaçlarının motor düzeyi sınaması (`adaptive_transport::diag_counters`).
//!
//! Düzenek: geri bildirimi aç profil (ileri 12 500 B/s, dönüş 62 B/s; `starved_line_sim`
//! göndericisinin kurulumu), 1 ms adımlı sürücü, deterministik ileri kayıp (her beşinci seq), ACK
//! sabit aralıkla ve sabit yol gecikmesiyle (o ana dek varmış seq'ler). Karar dizisi
//! `TransmitDecision` akışıdır.
//!
//! Sınananlar:
//! * sayaçlar açık/kapalı aynı karar dizisi (karar yolu sayaç okumaz);
//! * gerçek göndericide duruş çoklu atfı: tavan kapalı süre > 0, bit süreleri toplamı aşmaz,
//!   yalnız tavan ≤ tavan, epizot halkası taşmaz;
//! * PTO probu / ilan kovaları sayımı tutarlı (yararlı + gereksiz ≤ toplam);
//! * yapay küçük iz tavanı `diag_emit_log_truncated`'ı artırır, varsayılan tavan artırmaz.

use adaptive_transport::diag_counters::{ProbeBook, STALL_BITS, STALL_CEILING};
use adaptive_transport::pacer::LineModel;
use adaptive_transport::receiver::feedback_horizon_ns;
use adaptive_transport::sender::{
    AckInfo, Event, FeedbackStarvedRule, ForwardCopyRule, OpaqueUnit, Sender, Timer,
};
use std::time::Duration;

const MS: u64 = 1_000_000;
const SEC: u64 = 1_000_000_000;
const MTU: u64 = 1200;
const OVH: u64 = 28;
const PROFILE_UP: u64 = 12_500;
const PROFILE_DOWN: u64 = 62;
const FILE_BASE_ID: u64 = 1_000_000;
const FILE_UNIT: u64 = 1000;
/// Sürücünün tek yön gecikmesi (ileri = dönüş).
const ONE_WAY_NS: u64 = 300 * MS;
/// ACK aralığı: geri bildirim ufkunun (≈ 10,7 s) üstünde; uçuş tavanı ACK'ten önce dolar.
const ACK_EVERY_NS: u64 = 15 * SEC;
/// Deterministik ileri kayıp: seq bu sayıya bölünüyorsa düşer (%20).
const LOSS_MOD: u64 = 5;

fn sender() -> Sender {
    let mut s = Sender::with_cc_port();
    let t_ack = adaptive_transport::receiver::budgeted_ack_interval_ns(PROFILE_DOWN);
    s.set_cc_initial_window(PROFILE_UP * t_ack / SEC);
    let cap = PROFILE_UP * MTU / (MTU + OVH);
    s.set_cc_profile_pacing_cap(Some(cap));
    s.set_cc_feedback_starved(Some(FeedbackStarvedRule {
        pacing_cap_bps: cap,
        feedback_ns: feedback_horizon_ns(PROFILE_DOWN),
        line: LineModel {
            rate_bps: PROFILE_UP,
            datagram_overhead: OVH,
        },
        return_line: LineModel {
            rate_bps: PROFILE_DOWN,
            datagram_overhead: OVH,
        },
    }));
    s.set_forward_copy_rule(Some(ForwardCopyRule {
        below_id: 0,
        priority_below_id: FILE_BASE_ID,
        copies: 1,
        spacing_ns: 30 * MS,
    }));
    s
}

/// Karar dizisi: (an, seq, tür kodu, birim, boy).
type Trace = Vec<(u64, u64, String, u64, u64)>;

/// 1 ms adımlı sürücü: `units` dosya birimi 0'da, ACK `ACK_EVERY_NS`'de bir (varmış seq'ler).
fn drive(s: &mut Sender, units: u64, t_max_ns: u64) -> Trace {
    let mut trace = Trace::new();
    let mut sent: Vec<(u64, u64)> = Vec::new(); // (seq, gönderim anı)
    let rec = |decs: Vec<adaptive_transport::sender::TransmitDecision>,
               now: u64,
               trace: &mut Trace,
               sent: &mut Vec<(u64, u64)>| {
        for d in decs {
            trace.push((now, d.seq, format!("{:?}", d.kind), d.unit_id, d.size));
            sent.push((d.seq, now));
        }
    };
    for id in 0..units {
        let d = s.on_event(
            Event::AppData(OpaqueUnit {
                id: FILE_BASE_ID + id,
                size: FILE_UNIT,
            }),
            0,
        );
        rec(d, 0, &mut trace, &mut sent);
    }
    let mut now = 0;
    let mut next_ack = ACK_EVERY_NS;
    while now < t_max_ns {
        now += MS;
        if now >= next_ack {
            next_ack += ACK_EVERY_NS;
            // Varmış ve kaybolmamış seq'ler (ileri yol + dönüş yolu).
            let acked: Vec<u64> = sent
                .iter()
                .filter(|&&(seq, at)| seq % LOSS_MOD != 0 && at + 2 * ONE_WAY_NS <= now)
                .map(|&(seq, _)| seq)
                .collect();
            if !acked.is_empty() {
                let d = s.on_event(
                    Event::AckReceived(AckInfo {
                        acked_seqs: acked,
                        ack_delay: Duration::ZERO,
                    }),
                    now,
                );
                rec(d, now, &mut trace, &mut sent);
            }
        }
        let d = s.on_event(Event::TimerFired(Timer::Pto), now);
        rec(d, now, &mut trace, &mut sent);
    }
    trace
}

#[test]
fn counters_on_and_off_give_the_same_decisions() {
    let mut off = sender();
    let mut on = sender();
    on.set_diag_counters(true);
    let a = drive(&mut off, 400, 40 * SEC);
    let b = drive(&mut on, 400, 40 * SEC);
    assert!(a.len() > 120, "sürücü iletim üretmedi");
    assert_eq!(a, b, "sayaçlar karar dizisini değiştirdi");
    assert!(off.diag_counters().is_none());
    let c = on.diag_counters().expect("açık");
    let st = &c.stall_bulk;
    assert!(st.ns_total > 0, "duruş görülmedi");
    assert!(st.ns_by_bit[0] > 0, "tavan hiç kapalı görülmedi");
    for b in 0..STALL_BITS {
        assert!(st.ns_by_bit[b] <= st.ns_total);
    }
    assert!(st.ns_ceiling_only <= st.ns_by_bit[0]);
    assert_eq!(st.episodes().overflow(), 0);
    assert!(st.edges_total >= 1, "duruş hiç açılmadı");
    // Prob ve ilan sayımı kendi içinde tutarlı.
    let p = &c.probes;
    assert!(ProbeBook::sum(&p.useful) + ProbeBook::sum(&p.unnecessary) <= ProbeBook::sum(&p.total));
    assert!(c.acks_seen > 0);
    let declared: u64 = c.loss_timing.hist.iter().flatten().sum::<u64>()
        + c.loss_timing.unproven.iter().sum::<u64>();
    assert!(declared > 0, "%20 kayıpta ilan görülmedi");
    assert_eq!(c.loss_timing.proof_overflow, 0);
    assert_eq!(c.ack_shape.records.overflow(), 0);
    assert_eq!(
        c.ack_shape.records.len() as u64,
        c.ack_shape.qd_ns.count,
        "ACK başına kayıt ve dağılım aynı sayıda"
    );
}

/// Tavan tek başına kapalıyken (jeton dolu, hat boş: uzun boşta bekleme sonrası) maske yalnız tavan
/// bitidir; ACK tavanı açınca duruş kapanır (kenar).
#[test]
fn ceiling_only_stall_is_seen_and_closes_on_ack() {
    let mut s = sender();
    s.set_diag_counters(true);
    let _ = drive(&mut s, 400, 32 * SEC);
    let c = s.diag_counters().expect("açık");
    assert!(
        c.stall_bulk.ns_ceiling_only > 0,
        "15 s ACK aralığında tavan dolunca yalnız tavan duruşu bekleniyordu"
    );
    let any_ceiling = c
        .stall_bulk
        .episodes()
        .iter()
        .chain(c.stall_bulk.open_episode().iter())
        .any(|e| e.union_mask & STALL_CEILING != 0);
    assert!(any_ceiling, "tavan biti taşıyan epizot yok");
}

#[test]
fn small_artificial_emit_log_cap_counts_truncation() {
    let mut s = sender();
    s.set_diag_emit_log(true);
    s.set_diag_emit_log_cap_for_diag(8);
    let _ = drive(&mut s, 60, 6 * SEC);
    let log = s.take_diag_emit_log();
    assert_eq!(log.len(), 8, "tavan kadar kayıt");
    assert!(s.diag_emit_log_truncated() > 0, "kesilme sayılmadı");
    // Varsayılan tavan: kesilme yok.
    let mut d = sender();
    d.set_diag_emit_log(true);
    let _ = drive(&mut d, 60, 6 * SEC);
    assert_eq!(d.diag_emit_log_truncated(), 0);
    assert!(!d.take_diag_emit_log().is_empty());
}
