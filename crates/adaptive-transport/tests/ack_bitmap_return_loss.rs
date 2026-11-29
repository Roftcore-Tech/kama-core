//! [ACK-BITMAP · KALICI GERİLEME TESTİ] Dönüş yolunda ACK kaybı varken bitmap ACK'i (0x15) ile
//! geri bildirimi aç hatta canlılık: dosya biter, her kısa birim teslim edilir, uçuşta teyitsiz
//! kayıt birikmez.
//!
//! Korunan kusur (İŞ-32 / #225, 2026-11-21): bildirilmeyeni "bilinmiyor" sayan bir gönderici
//! kuralı, alıcı o seq'i bir daha bildirmezse teslim edilmiş birimi yalnız PTO probuyla teyit
//! ettirebilir; teyitsiz kayıtlar uçuş tavanını doldurur ve dosya ilerlemez (ölçüldü: 150 s'de
//! dosya bitmedi, 6 250 hattında 781 kayıt uçuşta, 224'ü teslim edilmiş kısa birim). Bitmap
//! alıcısı her seq'i ardışık iki ACK'te bildirir; ikisi de kaybolursa seq bir daha görünmez. Bu
//! test, o durumda göndericinin kapsam boşluğu kuralının (`loss::ThresholdLossDetector`,
//! `diag_ack_evidence_orphaned`) kaydı eşiğe açtığını ve oturumun ilerlediğini sınar.
//!
//! Düzenek (ayrık olay, deterministik; gerçek `Sender` + gerçek `Receiver`): `line_guard_sim.rs`
//! ve İŞ-32 kapsam matrisiyle aynı geri bildirimi aç profil kurulumu — profil 12 500 / 62 B/s,
//! `FeedbackStarvedRule`, PTT benzeri kısa birimlerin ACK'siz kopyaları; ileri hat FIFO (64 paket,
//! 300 ms, serileşmeden sonra %20 tohumlu kayıp), dönüş hattı 62 B/s, 300 ms. Dönüş hattında ACK
//! datagramı serileştikten sonra tohumlu olasılıkla düşer (`ack_loss_permille`). Dosya 41 × 1 000 B
//! ve her 8 birimde iki FEC onarım sembolü (manuel kip). Bu düzenekte PN = motor seq'i.
//!
//! [İZ-ÖZET] Her koşu göndericinin emisyon izini (adım başına tek boşaltma; bu dosyanın var olan
//! boşaltma noktası) ve alıcının çıkardığı her ACK'i (dönüşte düşenler dahil; `tests/iz_ozet`)
//! katlar; `iz_ozet_is_deterministic_and_sensitive` matrisi iki kez koşar. Tanıklık: alıcı bitmap
//! açık (0x15) ya da kapalı (0x14) gerçek `Receiver`, kanıt aralığı göndericiye
//! `set_next_ack_evidence` ile; ölçüm aralığı / `pair_rate` / `arrival_rate` verilmez; FEC manuel
//! (8 birimde 2 onarım); ileri kayıp sıralı LCG, dönüşte ACK kaybı (yok / tohumlu / ardışık çift).
//!
//! [ÖLÇÜM REJİMİ · S1a] `Arm::keyed`: ileri kayıp mantıksal iletime anahtarlı (`common::keyed`;
//! sınıf veri birimi / FEC paritesi `blok << 16 | ESI`, sıra iletim kararında, kuyrukta düşen
//! dahil); var olan kollar `false` (sıralı LCG, bayt aynı). `KAMA_ABRL_SEEDS` (salt okunur):
//! `bitmap_stays_live_under_return_ack_loss` varsayılan aralığı (1..=2) dışındaki tohumlar yalnız
//! rapor satırıdır; `keyed_forward_loss_report` bütün tohumlarda anahtarlı kolu raporlar.

mod common;
mod iz_ozet;

use std::collections::{HashMap, HashSet, VecDeque};

use common::keyed::{keyed_lost, OrdinalBook, KEY_CLASS_FEC, KEY_CLASS_UNIT, SIDE_SIM};
use common::tohum;
use iz_ozet::IzOzet;

use adaptive_transport::ack::{AckFrame, ACK_DATAGRAM_MAX_LINE_BYTES, FRAME_TYPE_ACK_BITMAP};
use adaptive_transport::pacer::LineModel;
use adaptive_transport::receiver::{feedback_horizon_ns, Receiver, RxDatagram, RxKind};
use adaptive_transport::return_path::AckObservation;
use adaptive_transport::sender::{
    AckInfo, EmitCause, Event, FecActuationMode, FeedbackStarvedRule, ForwardCopyRule, OpaqueUnit,
    Sender, SrLogicalRef, Timer, TransmitDecision, TransmitKind,
};

const MS: u64 = 1_000_000;
const SEC: u64 = 1_000_000_000;
const MTU: u64 = 1200;
const PROFILE_UP: u64 = 12_500;
const PROFILE_DOWN: u64 = 62;
const OVH: u64 = 28;
/// ACK datagramının çerçeve dışı zarfı OVH dışında kalan kısmı (handle 4 + seq 2 + etiket 16).
const ACK_SEAL: u64 = 22;
const ONE_WAY_NS: u64 = 300 * MS;
const QUEUE_PKTS: usize = 64;
const LOSS_PERMILLE: u64 = 200;
const FILE_UNITS: u64 = 41;
const FILE_UNIT: u64 = 1000;
const FILE_BASE_ID: u64 = 1_000_000;
const FEC_BLOCK: u64 = 8;
const FEC_PARITY: u16 = 2;
const VOICE_UNIT: u64 = 86;
const VOICE_PERIOD_NS: u64 = 200 * MS;
const VOICE_START_NS: u64 = 500 * MS;
/// Teslim edilmemiş sayılmak için kısa birimin koşu sonundan en az bu kadar önce sunulmuş olması.
const SETTLE_NS: u64 = 3 * SEC;
/// Bu süreden eski onarım sembolü koşu sonunda hâlâ uçuştaysa sızıntıdır.
const PARITY_STALE_NS: u64 = 40 * SEC;
const T_MAX_NS: u64 = 150 * SEC;
/// [S0b · SIRASIZ DOLGU] Yeniden sıralama kolunda ileri hatta geciktirilen seq'lerin periyodu
/// (`seq % REORDER_EVERY == REORDER_PHASE`). Asal periyot, FEC bloğunun (8) ve dört ACK'lik dönüş
/// kaybı deseninin katı değildir: geciken seq bloğun ve ACK deseninin her konumuna düşer.
const REORDER_EVERY: u64 = 13;
/// [S0b · SIRASIZ DOLGU] Geciken seq'in periyot içi konumu.
const REORDER_PHASE: u64 = 5;

fn lcg(x: &mut u64) -> u64 {
    *x = x
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *x >> 33
}

#[derive(Clone, Copy, Debug)]
struct Arm {
    bitmap: bool,
    real_up: u64,
    ack_loss: AckLoss,
    seed: u64,
    /// [S0b · SIRASIZ DOLGU] İleri hatta yeniden sıralama: her `REORDER_EVERY` seq'ten biri
    /// serileşmeden sonra bu kadar ns geç varır (kayıp/kuyruk kuralı aynen; `None` → FIFO, bugünkü
    /// kollar bayt bayt aynı).
    reorder_ns: Option<u64>,
    /// [ÖLÇÜM REJİMİ] İleri kayıp anahtarlı (`false` → sıralı LCG, var olan kollar).
    keyed: bool,
}

/// Dönüş yolunda ACK kaybı deseni.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AckLoss {
    None,
    /// Her ACK tohumlu olasılıkla (binde) düşer.
    Random(u64),
    /// Dört ACK'ten ikinci ve üçüncüsü düşer: ardışık iki kayıp, her seq'i kapsayan iki ACK'in
    /// ikisini de götürür (bitmap alıcısının tekrarını kesin aşan desen).
    ConsecutivePairs,
    /// [S0b] Dört ACK'ten yalnız dördüncüsü düşer: hiçbir kayıp ardışık değildir (bitmap
    /// alıcısının iki ACK'lik tekrarının tek kayba dayanıklılık iddiasını sınayan desen).
    Isolated,
}

impl std::fmt::Display for AckLoss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::None => write!(f, "yok"),
            Self::Random(p) => write!(f, "rastgele‰{p}"),
            Self::ConsecutivePairs => write!(f, "ardışık-çift"),
            Self::Isolated => write!(f, "tekil"),
        }
    }
}

struct Bottleneck {
    rate_bps: u64,
    busy: VecDeque<u64>,
    wire: VecDeque<(u64, u64, u64, TransmitKind)>,
    lcg: u64,
    /// [S0b · SIRASIZ DOLGU] Gecikmesi; `None` → FIFO.
    reorder_ns: Option<u64>,
    /// [S0b · SIRASIZ DOLGU] Geciken (FIFO dışı) datagramlar, `wire` ile aynı biçim.
    late: Vec<(u64, u64, u64, TransmitKind)>,
    /// [ÖLÇÜM REJİMİ] Anahtarlı kip: (tohum, iletim sırası defteri); `None` → sıralı LCG.
    keyed: Option<(u64, OrdinalBook)>,
    /// [ÖLÇÜM REJİMİ · S1a düzeltme] Kuyruğa giren iletimlerden anahtarlı karar verilenler ve
    /// hatta (kuyruk dışı) düşenler (salt gözlem; anahtarlı kolun gerçekten anahtarlı kayıp
    /// ürettiğinin kanıtı).
    keyed_decisions: u64,
    lost: u64,
}

/// [ÖLÇÜM REJİMİ] İletimin mantıksal anahtarı: FEC paritesi (blok, ESI), öbürü veri birimi.
fn key_of(d: &TransmitDecision) -> (u8, u64) {
    match d.send_record.map(|r| r.logical_ref) {
        Some(SrLogicalRef::Fec { block_id, esi }) if d.kind == TransmitKind::FecParity => {
            (KEY_CLASS_FEC, u64::from(block_id) << 16 | u64::from(esi))
        }
        _ => (KEY_CLASS_UNIT, d.unit_id),
    }
}

impl Bottleneck {
    fn send(&mut self, now: u64, d: &TransmitDecision) -> bool {
        // [ÖLÇÜM REJİMİ] Anahtarlı kipte sıra iletim kararında sayılır (kuyrukta düşen de).
        let key = self.keyed.as_mut().map(|(seed, book)| {
            let (class, id) = key_of(d);
            (*seed, class, id, book.next(class, id))
        });
        while self.busy.front().is_some_and(|&t| t <= now) {
            self.busy.pop_front();
        }
        if self.busy.len() >= QUEUE_PKTS {
            return true;
        }
        let start = self.busy.back().copied().unwrap_or(now).max(now);
        let done = start + (d.size + OVH) * SEC / self.rate_bps;
        self.busy.push_back(done);
        let lost = match key {
            Some((seed, class, id, ordinal)) => {
                self.keyed_decisions += 1;
                keyed_lost(seed, SIDE_SIM, class, id, ordinal, LOSS_PERMILLE)
            }
            None => lcg(&mut self.lcg) % 1000 < LOSS_PERMILLE,
        };
        if lost {
            self.lost += 1;
            return true;
        }
        if let Some(extra) = self
            .reorder_ns
            .filter(|_| d.seq % REORDER_EVERY == REORDER_PHASE)
        {
            self.late
                .push((done + ONE_WAY_NS + extra, d.seq, d.unit_id, d.kind));
            return false;
        }
        self.wire
            .push_back((done + ONE_WAY_NS, d.seq, d.unit_id, d.kind));
        false
    }

    /// `now`'a dek varan datagramlar varış sırasıyla. FIFO kolunda (`late` boş) `wire`'ın önü
    /// aynen; geciken datagramlar varış anına göre araya girer (aynı anda varanlarda FIFO önce).
    fn arrivals(&mut self, now: u64) -> Vec<(u64, u64, u64, TransmitKind)> {
        let mut due = Vec::new();
        while self.wire.front().is_some_and(|&(t, _, _, _)| t <= now) {
            due.push(self.wire.pop_front().expect("var"));
        }
        if self.late.iter().any(|&(t, _, _, _)| t <= now) {
            let (now_late, later): (Vec<_>, Vec<_>) =
                self.late.drain(..).partition(|&(t, _, _, _)| t <= now);
            self.late = later;
            due.extend(now_late);
            due.sort_by_key(|&(t, _, _, _)| t);
        }
        due
    }
}

/// Dönüş hattında yoldaki ACK: (varış anı, UDP gövdesi, teyit, kanıt aralığı).
type InFlightAck = (u64, u64, AckInfo, Option<(u64, u64)>);

struct ReturnLine {
    free_at: u64,
    loss: AckLoss,
    lcg: u64,
    wire: VecDeque<InFlightAck>,
    sent: u64,
    lost: u64,
    wire_bytes: u64,
}

impl ReturnLine {
    fn send(&mut self, now: u64, udp: u64, ack: AckInfo, evidence: Option<(u64, u64)>) {
        let start = self.free_at.max(now);
        self.free_at = start + (udp + OVH) * SEC / PROFILE_DOWN;
        self.sent += 1;
        self.wire_bytes += udp + OVH;
        // Kayıp hattı kullandıktan sonra (serileşme bedeli ödenir).
        let index = self.sent - 1;
        let drop = match self.loss {
            AckLoss::None => false,
            AckLoss::Random(p) => lcg(&mut self.lcg) % 1000 < p,
            AckLoss::ConsecutivePairs => matches!(index % 4, 1 | 2),
            AckLoss::Isolated => index % 4 == 3,
        };
        if drop {
            self.lost += 1;
            return;
        }
        self.wire
            .push_back((self.free_at + ONE_WAY_NS, udp, ack, evidence));
    }
}

#[derive(Debug, Default)]
struct Outcome {
    file_done_ns: Option<u64>,
    voice_offered: u64,
    voice_undelivered_settled: usize,
    parity_stale: usize,
    retx_total: usize,
    retx_unneeded: usize,
    pto_total: usize,
    pto_unneeded: usize,
    orphaned: u64,
    acks_sent: u64,
    acks_lost: u64,
    ack_wire_max: u64,
    ack_wire_bytes: u64,
    bitmap_frames: u64,
    end_ns: u64,
    inflight_end: usize,
    file_recovery_max_ns: u64,
    /// [S0b] Bir önceki çıkan bitmap ACK'iyle aynı `largest`'ı taşıyan bitmap ACK sayısı.
    equal_largest_acks: u64,
    /// [S0b] Ardışık iki çıkan ACK arasındaki en büyük süre (ns; I_k tepe değeri).
    ack_interval_max_ns: u64,
    /// [S0b] Ardışık bitmap ACK'lerinden birinin tabanı (`base_seq`) öncekinden küçük mü (gönderici
    /// kapsam boşluğu kuralının "taban yalnız ilerler" varsayımı) — sayım.
    base_regressions: u64,
    /// [İZ-ÖZET] Karar dizisinin özeti.
    iz: IzOzet,
    /// [ÖLÇÜM REJİMİ · S1a düzeltme] İleri hatta anahtarlı karar verilen ve hatta düşen iletim
    /// sayısı ([`Bottleneck::keyed_decisions`], [`Bottleneck::lost`]).
    fwd_keyed_decisions: u64,
    fwd_lost: u64,
}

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
        below_id: FILE_BASE_ID,
        priority_below_id: FILE_BASE_ID,
        copies: 4,
        spacing_ns: 40 * MS,
    }));
    s.set_fec_actuation_mode(FecActuationMode::Manual { enabled: true })
        .expect("manuel FEC kipi");
    s.set_diag_emit_log(true);
    s
}

fn run(arm: Arm) -> Outcome {
    run_iz(arm, IzOzet::new())
}

/// [`run`] ve özetin kipi (kayıtlı kip yalnız mutasyon sınamasında).
#[allow(clippy::too_many_lines, deprecated)] // `enqueue_fec_parity`: cc_port_sim ile aynı düzenek yolu
fn run_iz(arm: Arm, iz: IzOzet) -> Outcome {
    let mut s = sender();
    let mut r = Receiver::with_cc_port();
    r.set_return_bandwidth(Some(PROFILE_DOWN));
    r.set_ack_bitmap(arm.bitmap);
    let mut fwd = Bottleneck {
        rate_bps: arm.real_up,
        busy: VecDeque::new(),
        wire: VecDeque::new(),
        lcg: arm.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5151,
        reorder_ns: arm.reorder_ns,
        late: Vec::new(),
        keyed: arm.keyed.then(|| (arm.seed, OrdinalBook::default())),
        keyed_decisions: 0,
        lost: 0,
    };
    let mut ret = ReturnLine {
        free_at: 0,
        loss: arm.ack_loss,
        lcg: arm.seed.wrapping_mul(0xD1B5_4A32_D192_ED03) ^ 0xA5A5,
        wire: VecDeque::new(),
        sent: 0,
        lost: 0,
        wire_bytes: 0,
    };
    let mut o = Outcome {
        iz,
        ..Outcome::default()
    };
    let mut sent_at: HashMap<u64, u64> = HashMap::new();
    let mut dropped: HashSet<u64> = HashSet::new();
    let mut file_first: HashMap<u64, (u64, bool)> = HashMap::new();
    let mut delivered_at: HashMap<u64, u64> = HashMap::new();
    let emit = |decs: Vec<TransmitDecision>,
                now: u64,
                fwd: &mut Bottleneck,
                sent_at: &mut HashMap<u64, u64>,
                dropped: &mut HashSet<u64>,
                file_first: &mut HashMap<u64, (u64, bool)>| {
        for d in decs {
            if d.kind == TransmitKind::CsProbe {
                continue;
            }
            sent_at.insert(d.seq, now);
            let lost = fwd.send(now, &d);
            if lost {
                dropped.insert(d.seq);
            }
            if d.kind == TransmitKind::Data && d.unit_id >= FILE_BASE_ID {
                file_first.entry(d.unit_id).or_insert((now, lost));
            }
        }
    };
    for i in 0..FILE_UNITS {
        let id = FILE_BASE_ID + i;
        let decs = s.on_event(
            Event::AppData(OpaqueUnit {
                id,
                size: FILE_UNIT,
            }),
            0,
        );
        emit(
            decs,
            0,
            &mut fwd,
            &mut sent_at,
            &mut dropped,
            &mut file_first,
        );
        if (i + 1).is_multiple_of(FEC_BLOCK) {
            let block_id = u32::try_from(i / FEC_BLOCK).expect("blok");
            for esi in 0..FEC_PARITY {
                s.enqueue_fec_parity(block_id, 8 + esi, FILE_UNIT);
            }
        }
    }
    let mut file_left = FILE_UNITS;
    let mut next_voice = 0u64;
    let mut voice_offer_at: Vec<u64> = Vec::new();
    let mut tx_datagrams = 0u64;
    let mut last_bitmap: Option<(u64, u64)> = None;
    let mut last_ack_ns: Option<u64> = None;
    let mut now = 0u64;
    while now < T_MAX_NS {
        let mut decs = Vec::new();
        let voice_at = VOICE_START_NS + next_voice * VOICE_PERIOD_NS;
        if o.file_done_ns.is_none() && now >= voice_at {
            decs.extend(s.on_event(
                Event::AppData(OpaqueUnit {
                    id: next_voice,
                    size: VOICE_UNIT,
                }),
                now,
            ));
            voice_offer_at.push(now);
            next_voice += 1;
        }
        decs.extend(s.on_event(Event::TimerFired(Timer::Pto), now));
        if now.is_multiple_of(200 * MS) {
            decs.extend(s.on_event(Event::TimerFired(Timer::RtpropProbe), now));
        }
        tx_datagrams += decs
            .iter()
            .filter(|d| d.kind != TransmitKind::CsProbe)
            .count() as u64;
        emit(
            decs,
            now,
            &mut fwd,
            &mut sent_at,
            &mut dropped,
            &mut file_first,
        );
        r.set_uplink_yield(ret.free_at > now);
        let mut frames = Vec::new();
        for (_, seq, uid, kind) in fwd.arrivals(now) {
            let rx_kind = if kind == TransmitKind::FecParity {
                RxKind::FecShard {
                    block_id: 0,
                    esi: 0,
                    k_actual: 8,
                    is_repair: true,
                }
            } else {
                RxKind::Data
            };
            let out = r.on_datagram(
                RxDatagram {
                    seq,
                    unit_id: uid,
                    kind: rx_kind,
                },
                now,
            );
            for u in out.delivered {
                if delivered_at.insert(u, now).is_none() && u >= FILE_BASE_ID {
                    file_left -= 1;
                    if file_left == 0 {
                        o.file_done_ns = Some(now);
                    }
                }
            }
            frames.extend(out.ack);
        }
        frames.extend(r.on_ack_timer(now));
        for frame in frames {
            let bytes = frame.encode();
            o.iz.ack(now, &bytes);
            let udp = bytes.len() as u64 + ACK_SEAL;
            o.ack_wire_max = o.ack_wire_max.max(udp + OVH);
            // Gönderici tarafı: teldeki baytları çözer (bitmap biçimi açık uç).
            let got = AckFrame::decode_with_bitmap(&bytes).expect("kendi çerçevesi çözülür");
            o.bitmap_frames += u64::from(bytes[0] == FRAME_TYPE_ACK_BITMAP);
            if let Some(bm) = frame.bitmap.as_ref() {
                let (largest, base) = (u64::from(frame.largest_seq), u64::from(bm.base_seq));
                if let Some((prev_largest, prev_base)) = last_bitmap {
                    o.equal_largest_acks += u64::from(largest == prev_largest);
                    o.base_regressions += u64::from(base < prev_base);
                }
                last_bitmap = Some((largest, base));
            }
            if let Some(prev) = last_ack_ns {
                o.ack_interval_max_ns = o.ack_interval_max_ns.max(now - prev);
            }
            last_ack_ns = Some(now);
            let expected = r.largest_seq().unwrap_or(0) + 1;
            ret.send(
                now,
                udp,
                AckInfo {
                    acked_seqs: got.acked_full(expected),
                    ack_delay: got.ack_delay_duration(),
                },
                got.evidence_span_full(expected),
            );
        }
        while ret.wire.front().is_some_and(|&(t, _, _, _)| t <= now) {
            let (_, udp, ack, evidence) = ret.wire.pop_front().expect("var");
            s.observe_ack_feedback(
                AckObservation {
                    wire_bytes: udp,
                    seen_count: 0,
                    v2: evidence.is_none(),
                    sent_datagrams: tx_datagrams,
                },
                now,
            );
            if evidence.is_some() {
                s.set_next_ack_evidence(evidence);
            }
            let decs = s.on_event(Event::AckReceived(ack), now);
            emit(
                decs,
                now,
                &mut fwd,
                &mut sent_at,
                &mut dropped,
                &mut file_first,
            );
        }
        // [İZ-ÖZET] Var olan tek boşaltma noktası: pencere önce özete katlanır.
        let log = s.take_diag_emit_log();
        o.iz.emit_penceresi(&log);
        for e in log {
            match e.cause {
                EmitCause::Retransmit => {
                    o.retx_total += 1;
                    o.retx_unneeded += usize::from(delivered_at.contains_key(&e.unit_id));
                }
                EmitCause::PtoProbe => {
                    o.pto_total += 1;
                    o.pto_unneeded += usize::from(delivered_at.contains_key(&e.unit_id));
                }
                _ => {}
            }
        }
        let voice_left = (0..next_voice).any(|v| !delivered_at.contains_key(&v));
        if o.file_done_ns.is_some() && !voice_left {
            break;
        }
        now += MS;
    }
    o.end_ns = now;
    o.voice_offered = next_voice;
    o.voice_undelivered_settled = voice_offer_at
        .iter()
        .enumerate()
        .filter(|&(v, &t)| t + SETTLE_NS <= now && !delivered_at.contains_key(&(v as u64)))
        .count();
    let inflight = s.diag_inflight_seqs();
    o.inflight_end = inflight.len();
    o.parity_stale = inflight
        .iter()
        .filter(|&&(seq, _, _, kind)| {
            kind == TransmitKind::FecParity
                && sent_at
                    .get(&seq)
                    .is_some_and(|&t| now.saturating_sub(t) >= PARITY_STALE_NS)
        })
        .count();
    o.file_recovery_max_ns = file_first
        .iter()
        .filter(|(_, &(_, lost))| lost)
        .filter_map(|(u, &(t0, _))| delivered_at.get(u).map(|&t1| t1 - t0))
        .max()
        .unwrap_or(0);
    o.orphaned = s.diag_ack_evidence_orphaned();
    o.acks_sent = ret.sent;
    o.acks_lost = ret.lost;
    o.ack_wire_bytes = ret.wire_bytes;
    o.fwd_keyed_decisions = fwd.keyed_decisions;
    o.fwd_lost = fwd.lost;
    o
}

fn secs(ns: u64) -> String {
    format!("{:.2}", ns as f64 / SEC as f64)
}

/// Bitmap biçimi, iki gerçek hat (dürüst 12 500; iyimser profil altında 6 250), dönüşte ACK kaybı
/// yok / tohumlu %30 / ardışık çiftler (dört ACK'ten ikisi arka arkaya), iki tohum. Her kolda:
/// * dosya biter ve koşu sonundan ≥ 3 s önce sunulmuş her kısa birim teslim edilir (canlılık);
/// * onarım sembolü uçuşta birikmez;
/// * her ACK datagramı bugünkü tel tavanını (129 B) aşmaz ve dönüş hattının ACK baytı bütçeyi
///   (Y = %25) aşmaz;
/// * ACK kaybı yokken kapsam boşluğu oluşmaz (kural hiçbir kaydı açmaz).
///
/// V2 (0x14, spec §2.1 alıcısı) aynı senaryolarda yalnız GÖZLEM olarak yazdırılır.
#[test]
fn bitmap_stays_live_under_return_ack_loss() {
    let mut failures: Vec<String> = Vec::new();
    let mut orphaned_under_loss = 0u64;
    for real_up in [6_250u64, PROFILE_UP] {
        for ack_loss in [
            AckLoss::None,
            AckLoss::Random(300),
            AckLoss::ConsecutivePairs,
        ] {
            for (seed, extra) in tohum::all_seeds("KAMA_ABRL_SEEDS", 1..=2) {
                for bitmap in [false, true] {
                    let arm = Arm {
                        bitmap,
                        real_up,
                        ack_loss,
                        seed,
                        reorder_ns: None,
                        keyed: false,
                    };
                    let o = run(arm);
                    let tag = format!(
                        "{} hat={real_up} ack_kaybı={ack_loss} tohum={seed}",
                        if bitmap { "bitmap" } else { "v2" }
                    );
                    println!(
                        "BITMAP-DÖNÜŞ-KAYBI {tag}: dosya={} kısa_birim_teslimsiz={}/{} \
                         uçuş_sonu={} bayat_parite={} gereksiz_arq={}/{} gereksiz_pto={}/{} \
                         boşluk_açılan={} ack={} (kayıp {}) ack_tel_max={} B bitmap_çerçeve={} \
                         dosya_kurtarma_max={} son={}",
                        o.file_done_ns.map_or("YOK".into(), secs),
                        o.voice_undelivered_settled,
                        o.voice_offered,
                        o.inflight_end,
                        o.parity_stale,
                        o.retx_unneeded,
                        o.retx_total,
                        o.pto_unneeded,
                        o.pto_total,
                        o.orphaned,
                        o.acks_sent,
                        o.acks_lost,
                        o.ack_wire_max,
                        o.bitmap_frames,
                        secs(o.file_recovery_max_ns),
                        secs(o.end_ns),
                    );
                    if !bitmap {
                        continue;
                    }
                    let mut arm_failures = Vec::new();
                    if ack_loss == AckLoss::ConsecutivePairs {
                        if !extra {
                            orphaned_under_loss += o.orphaned;
                        }
                        if o.orphaned == 0 {
                            arm_failures
                                .push(format!("{tag}: ardışık ACK kaybı kapsam boşluğu üretmedi"));
                        }
                    }
                    // Dönüş bütçesi: Y = 250‰ × 62 B/s; kova tavanı (iki tam ACK) kadar pay.
                    let budget = PROFILE_DOWN * 250 / 1000 * o.end_ns / SEC
                        + 2 * ACK_DATAGRAM_MAX_LINE_BYTES as u64;
                    let checks = [
                        (o.bitmap_frames > 0, "bitmap çerçevesi üretilmedi"),
                        (o.file_done_ns.is_some(), "dosya bitmedi"),
                        (o.voice_undelivered_settled == 0, "teslimsiz kısa birim"),
                        (o.parity_stale == 0, "onarım sembolü uçuşta birikti"),
                        (
                            o.ack_wire_max <= ACK_DATAGRAM_MAX_LINE_BYTES as u64,
                            "ACK datagramı tel tavanını aştı",
                        ),
                        (o.ack_wire_bytes <= budget, "ACK baytı dönüş bütçesini aştı"),
                        (
                            ack_loss != AckLoss::None || o.orphaned == 0,
                            "ACK kaybı yokken kapsam boşluğu",
                        ),
                    ];
                    for (ok, what) in checks {
                        if !ok {
                            arm_failures.push(format!("{tag}: {what}"));
                        }
                    }
                    // [ÖLÇÜM REJİMİ] Ek tohum: aynı ölçütler, assert'siz rapor satırı.
                    if extra {
                        tohum::report_line(
                            &format!("abrl/{tag}"),
                            seed,
                            arm_failures.is_empty(),
                            &arm_failures.join("; "),
                        );
                    } else {
                        failures.extend(arm_failures);
                    }
                }
            }
        }
    }
    // Test boş değil: ACK kaybı en az bir kolda kapsam boşluğu üretti ve kural onu açtı.
    assert!(
        orphaned_under_loss > 0,
        "ACK kaybı hiç kapsam boşluğu üretmedi: kural sınanmadı"
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

/// [İZ-ÖZET] Matris: `bitmap_stays_live_under_return_ack_loss` kollarının tamamı (gerçek hat
/// {6 250, 12 500} × dönüş ACK kaybı {yok, ‰300, ardışık çift} × tohum 1–2 × alıcı {0x14, 0x15}).
/// Her hücre iki kez koşar ve özet aynıdır (belirlenim); her özet ACK ve emisyon kaydı taşır,
/// hiçbir boşaltma penceresi iz tavanına ulaşmaz. Pozitif kontrol: aynı hücrede tohum 1 ile 2 farklı
/// özet verir. Mutasyon sınaması (kayıtlı kip, bitmap 6 250 ardışık çift tohum 1): `at_ns` + 1 ns,
/// ACK baytında 1 bit, kayıt sayısında 1 fark özeti ayrı ayrı değiştirir. Satırlar
/// `İZ-ÖZET v1 duzenek=ack_bitmap_return_loss ...`.
#[test]
fn iz_ozet_is_deterministic_and_sensitive() {
    println!();
    for real_up in [6_250u64, PROFILE_UP] {
        for ack_loss in [
            AckLoss::None,
            AckLoss::Random(300),
            AckLoss::ConsecutivePairs,
        ] {
            for bitmap in [false, true] {
                let mut by_seed = Vec::new();
                for seed in 1..=2u64 {
                    let arm = Arm {
                        bitmap,
                        real_up,
                        ack_loss,
                        seed,
                        reorder_ns: None,
                        keyed: false,
                    };
                    let key = format!(
                        "alici={} hat={real_up} ack_kaybi={ack_loss} tohum={seed}",
                        if bitmap { "bitmap" } else { "v2" }
                    );
                    let a = run(arm).iz;
                    let b = run(arm).iz;
                    a.denetle(&key);
                    assert_eq!(a.ozet(), b.ozet(), "{key}: iki koşu farklı özet");
                    println!("{}", a.satir("ack_bitmap_return_loss", &key));
                    by_seed.push(a.ozet());
                }
                assert_ne!(
                    by_seed[0], by_seed[1],
                    "hat={real_up} {ack_loss} bitmap={bitmap}: tohumlar aynı özet"
                );
            }
        }
    }
    let arm = Arm {
        bitmap: true,
        real_up: 6_250,
        ack_loss: AckLoss::ConsecutivePairs,
        seed: 1,
        reorder_ns: None,
        keyed: false,
    };
    let rec = run_iz(arm, IzOzet::kayitli()).iz;
    assert_eq!(
        rec.ozet(),
        run(arm).iz.ozet(),
        "kayıtlı kip özeti değiştirdi"
    );
    rec.mutasyonlar_ozeti_degistirir("ack_bitmap_return_loss bitmap hat=6250 ardisik-cift tohum=1");
}

/// [S0b · SIRASIZ DOLGU] Ölçülen kolun gecikmesi (ns). 0,6 / 1,5 / 2,5 / 4 s gecikmeli kollarda
/// (a4081b2d alıcısı, 72 hücre) eşit-largest ACK hiç çıkmadı: dolgu akış sürerken gelir ve bütçe
/// zorlanan ACK'i bir sonraki ilerlemeye dek bekletir. 6 s'de geciken seq akış sonu sessizliğine
/// düşer ve dolu kovayla zorlanan ACK aynı `largest`'la çıkar (6 250 ardışık-çift kolunda 6
/// tohumun 5'inde birer kez).
const S0B_REORDER_NS: u64 = 6 * SEC;
/// [S0b · ÖN-KAYIT] Aşağıdaki matrisin S0b öncesi (alıcı a4081b2d: eşit largest geçmişe koşulsuz
/// yazılır) toplamları; değişiklikten ÖNCE bu dosyanın bu matrisiyle ölçüldü.
const S0B_BEFORE_ORPHANED: u64 = 2_144;
/// [S0b · ÖN-KAYIT] Aynı ölçümde teslim edilmiş birimin gereksiz yeniden iletimi toplamı.
const S0B_BEFORE_RETX_UNNEEDED: usize = 447;

/// [S0b · SIRASIZ DOLGU + DÖNÜŞ ACK KAYBI] Bitmap alıcısı, ileri hatta her 13 seq'ten biri 6 s geç
/// varır; dönüşte tekil (dört ACK'ten biri) ya da ardışık çift ACK kaybı; iki hat × 6 tohum.
///
/// Ön-kayıtlı kural (birim = tohum, karar toplamla; tek hücre farkı sıralı LCG kayması olabilir):
/// * kapsam boşluğu toplamı (`diag_ack_evidence_orphaned`) S0b öncesini aşmaz;
/// * gereksiz yeniden iletim toplamı S0b öncesini aşmaz;
/// * tekil ACK kaybında kapsam boşluğu oluşmaz (her seq iki ACK'te: tek kayıp bilgi yitirmez);
/// * bitmap tabanı ardışık ACK'lerde geri gitmez (göndericinin "taban yalnız ilerler" varsayımı);
/// * pozitif kontrol: matris en az bir eşit-largest ACK üretir (değişiklik sınandı).
///
/// Ortalama ACK tel boyu ve en büyük ACK aralığı (I_k) satırlarda raporlanır (kural değil).
///
/// Ölçülen (S0b ile): kapsam boşluğu 2 144 → 1 881, gereksiz yeniden iletim 447 → 411, eşit-largest
/// 5 → 5; yalnız eşit-largest üreten 5 hücre değişti (6 250 ardışık-çift, tohum 1/2/3/4/6). Bedel
/// tohum 3'te ölçüldü: eşit-largest ACK'ten sonraki planlı ACK 71 → 92 B, kova farkı ödeyene dek
/// 1,4 s geç çıktı; ortalama ACK tel boyu 85,7 → 86,1 B, en büyük I_k 12,67 s → 12,67 s.
#[test]
fn reorder_fill_under_return_ack_loss_does_not_regress() {
    let (mut orphaned, mut retx_unneeded, mut equal, mut acks, mut wire) =
        (0u64, 0usize, 0u64, 0u64, 0u64);
    let mut ik_max = 0u64;
    let mut failures: Vec<String> = Vec::new();
    for real_up in [6_250u64, PROFILE_UP] {
        for ack_loss in [AckLoss::Isolated, AckLoss::ConsecutivePairs] {
            for seed in 1..=6u64 {
                let o = run(Arm {
                    bitmap: true,
                    real_up,
                    ack_loss,
                    seed,
                    reorder_ns: Some(S0B_REORDER_NS),
                    keyed: false,
                });
                let tag = format!("hat={real_up} ack_kaybı={ack_loss} tohum={seed}");
                println!(
                    "S0B-SIRASIZ {tag}: dosya={} teslimsiz={} boşluk_açılan={} gereksiz_arq={}/{} \
                     gereksiz_pto={}/{} eşit_largest={} taban_geri={} ack={} (kayıp {}) \
                     ack_tel_toplam={} ack_tel_max={} ik_max={} son={}",
                    o.file_done_ns.map_or("YOK".into(), secs),
                    o.voice_undelivered_settled,
                    o.orphaned,
                    o.retx_unneeded,
                    o.retx_total,
                    o.pto_unneeded,
                    o.pto_total,
                    o.equal_largest_acks,
                    o.base_regressions,
                    o.acks_sent,
                    o.acks_lost,
                    o.ack_wire_bytes,
                    o.ack_wire_max,
                    secs(o.ack_interval_max_ns),
                    secs(o.end_ns),
                );
                orphaned += o.orphaned;
                retx_unneeded += o.retx_unneeded;
                equal += o.equal_largest_acks;
                acks += o.acks_sent;
                wire += o.ack_wire_bytes;
                ik_max = ik_max.max(o.ack_interval_max_ns);
                if o.file_done_ns.is_none() || o.voice_undelivered_settled > 0 {
                    failures.push(format!("{tag}: canlılık"));
                }
                if ack_loss == AckLoss::Isolated && o.orphaned > 0 {
                    failures.push(format!("{tag}: tekil ACK kaybında kapsam boşluğu"));
                }
                if o.base_regressions > 0 {
                    failures.push(format!("{tag}: bitmap tabanı geri gitti"));
                }
            }
        }
    }
    println!(
        "S0B-SIRASIZ TOPLAM: boşluk_açılan={orphaned} (önce {S0B_BEFORE_ORPHANED}) \
         gereksiz_arq={retx_unneeded} (önce {S0B_BEFORE_RETX_UNNEEDED}) eşit_largest={equal} \
         ack={acks} ack_tel_toplam={wire} ack_tel_ort={:.1} ik_max={}",
        wire as f64 / acks.max(1) as f64,
        secs(ik_max),
    );
    assert!(equal > 0, "eşit-largest ACK oluşmadı: değişiklik sınanmadı");
    assert!(
        orphaned <= S0B_BEFORE_ORPHANED,
        "kapsam boşluğu geriledi: {orphaned} > {S0B_BEFORE_ORPHANED}"
    );
    assert!(
        retx_unneeded <= S0B_BEFORE_RETX_UNNEEDED,
        "gereksiz yeniden iletim geriledi: {retx_unneeded} > {S0B_BEFORE_RETX_UNNEEDED}"
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

// ---------------------------------------------------------------------------------------------
// [ÖLÇÜM REJİMİ · S1a] Ortak anahtarlı kayıp: altın vektör ve anahtarlı ileri kayıp rapor kolu.
// ---------------------------------------------------------------------------------------------

/// Anahtarlı kaybın tek kaynağı bu düzenekte de altın vektörü verir.
#[test]
fn keyed_golden_vector_matches_in_this_harness() {
    common::keyed::assert_golden();
}

/// [ÖLÇÜM REJİMİ] `bitmap_stays_live_under_return_ack_loss` matrisi anahtarlı ileri kayıpla
/// (bitmap alıcısı; tohumlar `KAMA_ABRL_SEEDS`, varsayılan 1..=2). Yalnız rapor
/// (`ABRL-ANAHTARLI` satırları); yapısal iddialar: panik yok, iki koşu aynı karar özeti, ileri
/// hattın kararları anahtarlı yoldan verildi ve ileri hatta en az bir iletim düştü (anahtarlı yol
/// kırılırsa — kip `None`'a dönerse ya da `keyed_lost` hep `false` verirse — kırmızı).
#[test]
fn keyed_forward_loss_report() {
    println!();
    let mut seeds: Vec<u64> = (1..=2).collect();
    seeds.extend(tohum::extra_seeds("KAMA_ABRL_SEEDS", 1..=2));
    for real_up in [6_250u64, PROFILE_UP] {
        for ack_loss in [
            AckLoss::None,
            AckLoss::Random(300),
            AckLoss::ConsecutivePairs,
        ] {
            for &seed in &seeds {
                let arm = Arm {
                    bitmap: true,
                    real_up,
                    ack_loss,
                    seed,
                    reorder_ns: None,
                    keyed: true,
                };
                let o = run(arm);
                assert_eq!(
                    o.iz.ozet(),
                    run(arm).iz.ozet(),
                    "hat={real_up} {ack_loss} tohum {seed}: anahtarlı kol belirlenimsiz"
                );
                assert!(
                    o.fwd_keyed_decisions > 0 && o.fwd_lost > 0,
                    "hat={real_up} {ack_loss} tohum {seed}: anahtarlı kayıp yolu sınanmadı \
                     (anahtarlı karar {}, ileri düşen {})",
                    o.fwd_keyed_decisions,
                    o.fwd_lost
                );
                println!(
                    "ABRL-ANAHTARLI hat={real_up} ack_kaybı={ack_loss} tohum={seed}: dosya={} \
                     kısa_birim_teslimsiz={}/{} uçuş_sonu={} bayat_parite={} gereksiz_arq={}/{} \
                     gereksiz_pto={}/{} boşluk_açılan={} ack={} (kayıp {}) dosya_kurtarma_max={} \
                     son={} ileri_düşen={}/{}",
                    o.file_done_ns.map_or("YOK".into(), secs),
                    o.voice_undelivered_settled,
                    o.voice_offered,
                    o.inflight_end,
                    o.parity_stale,
                    o.retx_unneeded,
                    o.retx_total,
                    o.pto_unneeded,
                    o.pto_total,
                    o.orphaned,
                    o.acks_sent,
                    o.acks_lost,
                    secs(o.file_recovery_max_ns),
                    secs(o.end_ns),
                    o.fwd_lost,
                    o.fwd_keyed_decisions,
                );
            }
        }
    }
}
