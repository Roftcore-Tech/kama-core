//! [S1b · TEŞHİS SAYAÇLARI] Gönderici ve alıcının salt gözlem sayaçları (mekanizma 3, 5, 7, 8, 9).
//!
//! **Karar yolu bu modülün hiçbir değerini okumaz.** Yapılar yalnız [`crate::sender::Sender`] ve
//! [`crate::receiver::Receiver`] içindeki `diag_*` alanlarında, açıkça açıldıklarında (`None`
//! varsayılan) yazılır; erişim yalnız `diag_*` okuyucularıyla. Açık/kapalı koşuların karar dizisi
//! aynıdır (İZ-ÖZET sınaması: `tests/starved_line_sim.rs`).
//!
//! Ölçüm kuralları (adımın risk notları):
//! * **Çoklu atıf (R1).** Duruşta kapalı olan BÜTÜN kapılar ayrı bitlerle sayılır; ilk reddeden
//!   kapıya atıf yapılmaz. Toplam duruş süresi ([`StallGateCounters::ns_total`]) ve "yalnız tavan"
//!   süresi ([`StallGateCounters::ns_ceiling_only`]) ayrı tutulur: tavan açıldığında duruş hatta
//!   taşınırsa toplam değişmez, yalnız tavan düşer (sahte iyileşme görünmez).
//! * **Süre olaylar arası `dt` ile, sayım kenarda (R2).** Bir olay aralığı `(önceki, şimdi]` önceki
//!   olayın bıraktığı kapı durumuna yazılır; sayım yalnız kapalı → açık kenarında. Böylece 1 ms
//!   pompalı ürün ile adım adım sim aynı duruşu aynı süre ve kenar sayısıyla gösterir (zamanla
//!   açılan kapı — jeton, hat — en çok bir tick çözünürlüğüyle).
//! * **Sınırlı bellek (R3, SR-AUDIT-001).** Her kayıt listesi sabit tavanlı halkadır; dolunca en
//!   eski kayıt düşer ve `*_overflow` sayacı artar. Düzenekler taşmayı sıfır bekler.
//! * **Taşma (R6).** Bütün aritmetik `saturating_*`; release koşusunda taşma görünmez kalmaz.

use std::collections::{BTreeMap, VecDeque};

// ---------------------------------------------------------------------------------------------
// Ortak: log2 kovalı histogram
// ---------------------------------------------------------------------------------------------

/// [S1b] Log2 histogram kova sayısı: kova `k` = `[2^(k−1), 2^k)` (kova 0 = değer 0). 64 kova
/// `u64`'ün tamamını kapsar (son kova `≥ 2^62`).
pub const LOG2_BUCKETS: usize = 64;

/// [S1b] Log2 kovalı histogram (değer dağılımı; sayım + en büyük + toplam).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Log2Hist {
    pub buckets: [u64; LOG2_BUCKETS],
    pub count: u64,
    pub max: u64,
    pub sum: u64,
}

impl Default for Log2Hist {
    fn default() -> Self {
        Self {
            buckets: [0; LOG2_BUCKETS],
            count: 0,
            max: 0,
            sum: 0,
        }
    }
}

impl Log2Hist {
    /// Değerin kovası: 0 → 0, aksi hâlde `64 − leading_zeros` (en çok 63'e kırpılır).
    #[must_use]
    pub fn bucket_of(v: u64) -> usize {
        let b = (u64::BITS - v.leading_zeros()) as usize;
        b.min(LOG2_BUCKETS - 1)
    }

    pub fn add(&mut self, v: u64) {
        let b = Self::bucket_of(v);
        self.buckets[b] = self.buckets[b].saturating_add(1);
        self.count = self.count.saturating_add(1);
        self.max = self.max.max(v);
        self.sum = self.sum.saturating_add(v);
    }
}

/// [S1b] Sabit tavanlı halka: dolunca en eski kayıt düşer, `overflow` artar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagRing<T> {
    cap: usize,
    items: VecDeque<T>,
    overflow: u64,
}

impl<T> DiagRing<T> {
    /// `cap` kayıtlık halka (en az 1).
    #[must_use]
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            items: VecDeque::new(),
            overflow: 0,
        }
    }

    pub fn push(&mut self, v: T) {
        if self.items.len() >= self.cap {
            self.items.pop_front();
            self.overflow = self.overflow.saturating_add(1);
        }
        self.items.push_back(v);
    }

    /// Halkadaki kayıtlar (eskiden yeniye).
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Tavan yüzünden düşen kayıt sayısı.
    #[must_use]
    pub fn overflow(&self) -> u64 {
        self.overflow
    }

    #[must_use]
    pub fn cap(&self) -> usize {
        self.cap
    }
}

// ---------------------------------------------------------------------------------------------
// Duruş kapıları (mekanizma 3: uçuş tavanı ↔ hat ↔ jeton ↔ başlangıç bütçesi ↔ çift)
// ---------------------------------------------------------------------------------------------

/// [S1b · DURUŞ] Uçuş tavanı kapalı: `inflight + boy > cc_window` (`Sender::cc_fits`).
pub const STALL_CEILING: u8 = 1 << 0;
/// [S1b · DURUŞ] Başlangıç / ölçüm boşluğu bütçesi aday iletimi kabul etmiyor
/// (`LineGuard::start_budget_admits`; öncelikli şerit muaf).
pub const STALL_START_BUDGET: u8 = 1 << 1;
/// [S1b · DURUŞ] Hat modeli kapalı: kendi kuyruğumuz burst payını aşıyor (`TokenBucket::line_is_open`).
pub const STALL_LINE: u8 = 1 << 2;
/// [S1b · DURUŞ] Pacer jetonu aday boyuna yetmiyor (`TokenBucket::tokens`).
pub const STALL_TOKEN: u8 = 1 << 3;
/// [S1b · DURUŞ] Hat kapalı VE çift kipi açık. Çift kipi `pacer.rs` `try_send`'de ayrı bir ret
/// üretmez (yalnız çiftin ikincisini erken geçirir); bu bit hat kapanmasının çift kipindeyken mi
/// olduğunu ayırır. Her zaman [`STALL_LINE`] ile birlikte kurulur.
pub const STALL_PAIR: u8 = 1 << 4;
/// [S1b · DURUŞ] Bekleyen iş var ama yukarıdaki kapıların hiçbiri kapalı değil (atıfsız duruş:
/// ARQ planı, kopya vadesi, uygulama sınırı vb.). Toplam duruşa girer; atıf boşluğu görünür kalır.
pub const STALL_OTHER: u8 = 1 << 5;
/// [S1b · DURUŞ] Bit sayısı (sayaç dizilerinin boyu).
pub const STALL_BITS: usize = 6;
/// [S1b · DURUŞ] Bitlerin rapor adları ([`STALL_BITS`] sırasıyla).
pub const STALL_BIT_NAMES: [&str; STALL_BITS] = [
    "tavan",
    "baslangic_butcesi",
    "hat",
    "jeton",
    "cift",
    "diger",
];

/// [S1b · DURUŞ] Kapalı duruş kaydı tavanı (SR-AUDIT-001). 60 s ürün koşusunda gözlenen duruş
/// sayısı onlar mertebesidir; 256 kayıt bunun bir büyüklük üstü. Dolunca en eski kayıt düşer.
pub const STALL_EPISODE_CAP: usize = 256;

/// [S1b · DURUŞ] Duruş sayılan en kısa emisyonsuz aralık (ns). Altı pacing boşluğudur: profil
/// hattında (12 500 B/s) bir tam datagramın (1 200 + 28 B) serileşmesi ≈ 98 ms, çift kipinde
/// iki datagram ≈ 196 ms; kendi kuyruğumuzun hat kapısı bu kadar kapalı kalır ve bu duruş değildir.
/// 250 ms çiftin üstünde ve PTT sınırının (1 s) dörtte biridir: PTT'yi geciktiren her tutma görünür.
pub const STALL_MIN_NS: u64 = 250_000_000;

/// [S1b · DURUŞ] Bir duruş epizodu: sınıfın bekleyen işi varken sınıfın hiç emisyon yapmadığı
/// kesintisiz aralık (`[start_ns, end_ns)`, en az [`STALL_MIN_NS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StallEpisode {
    pub start_ns: u64,
    pub end_ns: u64,
    /// Epizot boyunca görülen bütün bitlerin birleşimi.
    pub union_mask: u8,
    /// Bit başına kapalı kalma süresi (ns; çoklu atıf — toplamları süreyi aşabilir).
    pub ns_by_bit: [u64; STALL_BITS],
    /// Yalnız tavanın kapalı olduğu süre (ns).
    pub ns_ceiling_only: u64,
}

/// [S1b · DURUŞ] Bir iş sınıfının (öncelikli şerit ya da öbürü) duruş kapısı sayaçları. Girdi her
/// olay sonunda (an, kapı maskesi, bu olayda sınıfın emisyonu oldu mu)'dur ([`Self::observe`]).
///
/// * **Kapı süresi** ([`Self::gate_ns_by_bit`]): olay aralığı `(önceki, şimdi]` önceki maskenin
///   her bitine yazılır (pacing boşlukları dahil; kapıların toplam kapalı kalma süresi).
/// * **Duruş**: bekleyen iş varken sınıfın emisyon yapmadığı aralık. Emisyon ya da işin bitmesi
///   aralığı kapatır (kapalı → açık kenarı); en az [`STALL_MIN_NS`] sürdüyse duruştur: süresi
///   [`Self::ns_total`]'a, aralığın bit başına kapalı süreleri [`Self::ns_by_bit`]'e, yalnız
///   tavanın kapalı olduğu kısmı [`Self::ns_ceiling_only`]'ye, kenar [`Self::edges_total`]'a ve
///   aralıkta görülen her bitin kenarı [`Self::edges_by_bit`]'e yazılır. Kısa aralık pacing
///   boşluğudur ([`Self::pacing_gaps`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StallGateCounters {
    last_ns: Option<u64>,
    mask: u8,
    /// Bit başına kapı kapalı süresi (ns; bütün olay aralıkları).
    pub gate_ns_by_bit: [u64; STALL_BITS],
    /// Toplam duruş süresi (ns).
    pub ns_total: u64,
    /// Duruşlarda bit başına kapalı süre (ns; çoklu atıf).
    pub ns_by_bit: [u64; STALL_BITS],
    /// Duruşlarda yalnız tavanın (maske = [`STALL_CEILING`]) kapalı olduğu süre (ns).
    pub ns_ceiling_only: u64,
    /// Duruş sayısı (kapalı → açık kenarı).
    pub edges_total: u64,
    /// Bitin görüldüğü duruş sayısı (kenarda sayılır).
    pub edges_by_bit: [u64; STALL_BITS],
    /// [`STALL_MIN_NS`]'ten kısa emisyonsuz aralık sayısı ve süresi (pacing boşluğu).
    pub pacing_gaps: u64,
    pub pacing_gap_ns: u64,
    open: Option<StallEpisode>,
    episodes: DiagRing<StallEpisode>,
}

impl Default for StallGateCounters {
    fn default() -> Self {
        Self::with_cap(STALL_EPISODE_CAP)
    }
}

impl StallGateCounters {
    /// Epizot halkası `cap` kayıtlık sayaçlar (sınama için küçük tavan).
    #[must_use]
    pub fn with_cap(cap: usize) -> Self {
        Self {
            last_ns: None,
            mask: 0,
            gate_ns_by_bit: [0; STALL_BITS],
            ns_total: 0,
            ns_by_bit: [0; STALL_BITS],
            ns_ceiling_only: 0,
            edges_total: 0,
            edges_by_bit: [0; STALL_BITS],
            pacing_gaps: 0,
            pacing_gap_ns: 0,
            open: None,
            episodes: DiagRing::new(cap),
        }
    }

    fn add_bits(acc: &mut [u64; STALL_BITS], mask: u8, dt: u64) {
        for (bit, ns) in acc.iter_mut().enumerate() {
            if mask & (1 << bit) != 0 {
                *ns = ns.saturating_add(dt);
            }
        }
    }

    /// `now_ns` anındaki kapı maskesi (`0` = sınıfın bekleyen işi yok) ve bu olayda sınıfın
    /// emisyonu oldu mu. `(önceki, now]` aralığı önceki maskeye yazılır.
    pub fn observe(&mut self, now_ns: u64, mask: u8, emitted: bool) {
        let prev = self.mask;
        if let Some(last) = self.last_ns {
            let dt = now_ns.saturating_sub(last);
            if prev != 0 && dt > 0 {
                Self::add_bits(&mut self.gate_ns_by_bit, prev, dt);
                if let Some(ep) = self.open.as_mut() {
                    Self::add_bits(&mut ep.ns_by_bit, prev, dt);
                    if prev == STALL_CEILING {
                        ep.ns_ceiling_only = ep.ns_ceiling_only.saturating_add(dt);
                    }
                }
            }
        }
        if emitted || mask == 0 {
            if let Some(mut ep) = self.open.take() {
                ep.end_ns = now_ns;
                self.close(ep);
            }
        } else if let Some(ep) = self.open.as_mut() {
            ep.union_mask |= mask;
        }
        if mask != 0 && self.open.is_none() {
            self.open = Some(StallEpisode {
                start_ns: now_ns,
                union_mask: mask,
                ..StallEpisode::default()
            });
        }
        self.mask = mask;
        self.last_ns = Some(now_ns);
    }

    fn close(&mut self, ep: StallEpisode) {
        let dur = ep.end_ns.saturating_sub(ep.start_ns);
        if dur < STALL_MIN_NS {
            self.pacing_gaps = self.pacing_gaps.saturating_add(1);
            self.pacing_gap_ns = self.pacing_gap_ns.saturating_add(dur);
            return;
        }
        self.ns_total = self.ns_total.saturating_add(dur);
        self.ns_ceiling_only = self.ns_ceiling_only.saturating_add(ep.ns_ceiling_only);
        for (bit, (ns, e)) in self
            .ns_by_bit
            .iter_mut()
            .zip(self.edges_by_bit.iter_mut())
            .enumerate()
        {
            *ns = ns.saturating_add(ep.ns_by_bit[bit]);
            if ep.union_mask & (1 << bit) != 0 {
                *e = e.saturating_add(1);
            }
        }
        self.edges_total = self.edges_total.saturating_add(1);
        self.episodes.push(ep);
    }

    /// Son gözlenen maske.
    #[must_use]
    pub fn mask(&self) -> u8 {
        self.mask
    }

    /// Süren (kapanmamış) emisyonsuz aralık.
    #[must_use]
    pub fn open_episode(&self) -> Option<StallEpisode> {
        self.open
    }

    /// Kapanmış duruşlar (eskiden yeniye; halka).
    #[must_use]
    pub fn episodes(&self) -> &DiagRing<StallEpisode> {
        &self.episodes
    }
}

// ---------------------------------------------------------------------------------------------
// PTO probu ve kör süpürme kopyası sınıflaması (mekanizma 5, 9)
// ---------------------------------------------------------------------------------------------

/// [S1b · PROB] Probun çıktığı yol (`sender.rs` `emit_tail_probe` / `e2a_emit_second_probe` /
/// `emit_new_data_probe`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeKind {
    /// ARQ kuyruğunun sıra başı prob olarak (`diag_cc_pto_from_arq`).
    ArqHead = 0,
    /// Uçuştaki hedefin kopyası (birinci prob).
    InflightTarget = 1,
    /// [E2a PTO 2] İkinci prob.
    Second = 2,
    /// [CC-PORT U17] Yeni veri taşıyan prob.
    NewData = 3,
}

/// [S1b · PROB] Tür sayısı.
pub const PROBE_KINDS: usize = 4;
/// [S1b · PROB] Şerit sayısı: 0 = öncelikli (PTT, denetim, metin), 1 = öbürü.
pub const PROBE_LANES: usize = 2;
/// [S1b · PROB] Açık (hükümsüz) prob kaydı tavanı (SR-AUDIT-001). Bir ACK aralığında çıkan prob
/// sayısı tek haneli; 256 kayıt birkaç düzine aralığı kapsar.
pub const PROBE_OPEN_CAP: usize = 256;
/// [S1b · PROB] "Yararlı" hükmünden sonra hedefi yine de teyit edilen kayıtların izlendiği tavan.
pub const PROBE_LATE_CAP: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OpenProbe {
    probe_seq: u64,
    target_seq: u64,
    kind: usize,
    lane: usize,
}

/// [S1b · PROB] Prob defteri. Hüküm kuralı (ilk gerçekleşen):
/// * **gereksiz** — hedef iletim (aslı) teyit edildi: asıl ulaşmıştı, prob fazlaydı;
/// * **yararlı** — prob teyit edildi ve hedef o ana dek teyit edilmedi (gerçekten kayıp).
///   Sonradan hedef de teyit edilirse (dönüş sırasızlığı, geç asıl) [`Self::useful_then_target_acked`]
///   artar; hüküm değişmez (iki sayı birlikte okunur).
///
/// Ne hedefi ne probu teyit edilen kayıt açık kalır; ikisi de uçuştan teyitsiz çıktıysa (kayıp
/// ilanı, emeklilik) [`Self::prune`] onu hükümsüz kapatır ([`Self::unresolved`]); tavanı aşınca
/// düşer ([`Self::open_overflow`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeBook {
    pub total: [[u64; PROBE_KINDS]; PROBE_LANES],
    pub unnecessary: [[u64; PROBE_KINDS]; PROBE_LANES],
    pub useful: [[u64; PROBE_KINDS]; PROBE_LANES],
    pub useful_then_target_acked: u64,
    /// Hedef de prob da teyitsiz uçuştan çıktı (ikisi de kayıp ilan edildi ya da emekli).
    pub unresolved: u64,
    /// Son ACK'ten bu yana çıkan prob ve bir ACK aralığındaki en çok prob.
    pub since_ack: u64,
    pub max_per_ack_interval: u64,
    open: VecDeque<OpenProbe>,
    open_cap: usize,
    /// Hükümsüz düşen açık kayıt.
    pub open_overflow: u64,
    late: VecDeque<u64>,
}

impl Default for ProbeBook {
    fn default() -> Self {
        Self::with_cap(PROBE_OPEN_CAP)
    }
}

impl ProbeBook {
    #[must_use]
    pub fn with_cap(open_cap: usize) -> Self {
        Self {
            total: [[0; PROBE_KINDS]; PROBE_LANES],
            unnecessary: [[0; PROBE_KINDS]; PROBE_LANES],
            useful: [[0; PROBE_KINDS]; PROBE_LANES],
            useful_then_target_acked: 0,
            unresolved: 0,
            since_ack: 0,
            max_per_ack_interval: 0,
            open: VecDeque::new(),
            open_cap: open_cap.max(1),
            open_overflow: 0,
            late: VecDeque::new(),
        }
    }

    /// Prob çıktı: `probe_seq` probun seq'i, `target_seq` hedef iletim.
    pub fn on_probe(&mut self, probe_seq: u64, target_seq: u64, kind: usize, priority: bool) {
        let kind = kind.min(PROBE_KINDS - 1);
        let lane = usize::from(!priority);
        self.total[lane][kind] = self.total[lane][kind].saturating_add(1);
        self.since_ack = self.since_ack.saturating_add(1);
        if self.open.len() >= self.open_cap {
            self.open.pop_front();
            self.open_overflow = self.open_overflow.saturating_add(1);
        }
        self.open.push_back(OpenProbe {
            probe_seq,
            target_seq,
            kind,
            lane,
        });
    }

    /// ACK çerçevesi işlendi; `acked_sorted` = çerçevenin teyit ettiği seq'ler (artan sıralı).
    pub fn on_ack(&mut self, acked_sorted: &[u64]) {
        let has = |s: u64| acked_sorted.binary_search(&s).is_ok();
        let mut i = 0;
        while i < self.open.len() {
            let p = self.open[i];
            if has(p.target_seq) {
                self.unnecessary[p.lane][p.kind] =
                    self.unnecessary[p.lane][p.kind].saturating_add(1);
                self.open.remove(i);
            } else if has(p.probe_seq) {
                self.useful[p.lane][p.kind] = self.useful[p.lane][p.kind].saturating_add(1);
                if self.late.len() >= PROBE_LATE_CAP {
                    self.late.pop_front();
                }
                self.late.push_back(p.target_seq);
                self.open.remove(i);
            } else {
                i += 1;
            }
        }
        let before = self.late.len();
        self.late.retain(|&t| !has(t));
        let late = (before - self.late.len()) as u64;
        self.useful_then_target_acked = self.useful_then_target_acked.saturating_add(late);
        self.max_per_ack_interval = self.max_per_ack_interval.max(self.since_ack);
        self.since_ack = 0;
    }

    /// Hedefi de probu da `live_sorted`'da (uçuştaki seq'ler, artan) olmayan açık kayıtları
    /// hükümsüz kapatır. [`Self::on_ack`]'ten SONRA çağrılır (teyit önce sınıflanır).
    pub fn prune(&mut self, live_sorted: &[u64]) {
        let live = |s: u64| live_sorted.binary_search(&s).is_ok();
        let before = self.open.len();
        self.open
            .retain(|p| live(p.target_seq) || live(p.probe_seq));
        let gone = (before - self.open.len()) as u64;
        self.unresolved = self.unresolved.saturating_add(gone);
    }

    /// Hükümsüz açık kayıt sayısı.
    #[must_use]
    pub fn open_len(&self) -> usize {
        self.open.len()
    }

    /// Toplam (bütün tür ve şeritler).
    #[must_use]
    pub fn sum(m: &[[u64; PROBE_KINDS]; PROBE_LANES]) -> u64 {
        m.iter().flatten().fold(0u64, |a, &b| a.saturating_add(b))
    }
}

// ---------------------------------------------------------------------------------------------
// Kanıtlı delik → kayıp ilanı zamanlaması (mekanizma 5, 9)
// ---------------------------------------------------------------------------------------------

/// [S1b · İLAN] İlan anının, deliği ilk kanıtlayan ACK'e göre kovası.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclBucket {
    /// Deliği kanıtlayan ACK'in işlenmesi içinde (paket/zaman eşiği ACK'te).
    SameAck = 0,
    /// Kanıtlayan ACK ile aynı `now_ns`'te çalışan `Timer::Pto`'da.
    SamePtoInstant = 1,
    /// Sonraki bir `Timer::Pto`'da.
    LaterPto = 2,
    /// Sonraki bir ACK'te.
    LaterAck = 3,
}

/// [S1b · İLAN] Kova sayısı.
pub const DECL_BUCKETS: usize = 4;

/// [S1b · İLAN] Deliği kanıtlayan ACK'in türü. Gönderici yalnız oturumun ilk ACK'ini kendisi
/// bilir; öbür türleri düzenek `Sender::note_next_ack_kind_for_diag` ile verir (verilmezse
/// [`AckKindDiag::Unnoted`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AckKindDiag {
    /// Oturumun ilk ACK'i.
    First = 0,
    /// Planlı (bütçeli) ACK.
    Planned = 1,
    /// Daralma / yükseliş alarmının ACK'i.
    Alarm = 2,
    /// Zorlanan (zamanlayıcı / kota dışı) ACK.
    Forced = 3,
    /// Tür bildirilmedi.
    Unnoted = 4,
}

/// [S1b · İLAN] Tür sayısı.
pub const ACK_KINDS: usize = 5;
/// [S1b · İLAN] Kanıtlı delik kaydı tavanı (SR-AUDIT-001): bitmap ACK'in kapsadığı en çok seq
/// (`ACK_BITMAP_MAX_BITS`) mertebesinin birkaç katı.
pub const HOLE_PROOF_CAP: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HoleProof {
    ack_index: u64,
    at_ns: u64,
    kind: usize,
}

/// [S1b · İLAN] Kanıtlı delik ilan anı histogramı. "Kanıtlı delik" = bir ACK işlendikten sonra
/// `largest_acked`'ın altında kalan, hâlâ uçuştaki iletim. Delik dolarsa (geç teyit) kaydı düşer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LossTimingCounters {
    /// `[ACK türü][kova]`.
    pub hist: [[u64; DECL_BUCKETS]; ACK_KINDS],
    /// Delik kanıtı olmadan ilan edilen kayıp: `[0]` ACK'te, `[1]` PTO'da (kuyruk sonu zaman eşiği).
    pub unproven: [u64; 2],
    /// Teyitle dolan kanıtlı delik (ilan edilmeden).
    pub holes_filled: u64,
    /// İlan edilmeden ve teyit edilmeden uçuştan çıkan kanıtlı delik (emeklilik, kararsız kopya,
    /// teyitli birim): sonraki ACK'in delik kümesinde yok.
    pub holes_retired: u64,
    /// Tavan yüzünden düşen kanıt kaydı.
    pub proof_overflow: u64,
    ack_index: u64,
    in_ack: bool,
    proofs: BTreeMap<u64, HoleProof>,
    cap: usize,
}

impl Default for LossTimingCounters {
    fn default() -> Self {
        Self::with_cap(HOLE_PROOF_CAP)
    }
}

impl LossTimingCounters {
    #[must_use]
    pub fn with_cap(cap: usize) -> Self {
        Self {
            hist: [[0; DECL_BUCKETS]; ACK_KINDS],
            unproven: [0; 2],
            holes_filled: 0,
            holes_retired: 0,
            proof_overflow: 0,
            ack_index: 0,
            in_ack: false,
            proofs: BTreeMap::new(),
            cap: cap.max(1),
        }
    }

    /// ACK işlenmeye başladı (sıra numarası artar). Biten ACK [`Self::end_ack`] ile kapanır.
    pub fn begin_ack(&mut self) {
        self.ack_index = self.ack_index.saturating_add(1);
        self.in_ack = true;
    }

    /// ACK işlenmesi bitti: sonraki ilanlar PTO'ya aittir.
    pub fn end_ack(&mut self) {
        self.in_ack = false;
    }

    /// Bu ACK'in teyit ettiği seq'ler: kanıtlı delik dolduysa kayıt düşer.
    pub fn on_acked(&mut self, acked: &[u64]) {
        for s in acked {
            if self.proofs.remove(s).is_some() {
                self.holes_filled = self.holes_filled.saturating_add(1);
            }
        }
    }

    /// Bu ACK'ten sonra `largest_acked`'ın altında kalan uçuştaki seq'ler (artan sıra). Kümede
    /// olmayan eski kanıtlar (ilansız ve teyitsiz uçuştan çıktı) [`Self::holes_retired`]'a düşer.
    pub fn on_holes(&mut self, holes: &[u64], now_ns: u64, kind: AckKindDiag) {
        let before = self.proofs.len();
        self.proofs.retain(|s, _| holes.binary_search(s).is_ok());
        let gone = (before - self.proofs.len()) as u64;
        self.holes_retired = self.holes_retired.saturating_add(gone);
        for &s in holes {
            if self.proofs.contains_key(&s) {
                continue;
            }
            if self.proofs.len() >= self.cap {
                self.proofs.pop_first();
                self.proof_overflow = self.proof_overflow.saturating_add(1);
            }
            self.proofs.insert(
                s,
                HoleProof {
                    ack_index: self.ack_index,
                    at_ns: now_ns,
                    kind: kind as usize,
                },
            );
        }
    }

    /// `seq` kayıp ilan edildi (`now_ns`; ACK içinde mi [`Self::begin_ack`] durumundan).
    pub fn on_declared(&mut self, seq: u64, now_ns: u64) {
        let Some(p) = self.proofs.remove(&seq) else {
            let i = usize::from(!self.in_ack);
            self.unproven[i] = self.unproven[i].saturating_add(1);
            return;
        };
        let bucket = if self.in_ack {
            if p.ack_index == self.ack_index {
                DeclBucket::SameAck
            } else {
                DeclBucket::LaterAck
            }
        } else if p.at_ns == now_ns {
            DeclBucket::SamePtoInstant
        } else {
            DeclBucket::LaterPto
        };
        let k = p.kind.min(ACK_KINDS - 1);
        self.hist[k][bucket as usize] = self.hist[k][bucket as usize].saturating_add(1);
    }

    /// Açık kanıt kaydı sayısı.
    #[must_use]
    pub fn open_proofs(&self) -> usize {
        self.proofs.len()
    }
}

// ---------------------------------------------------------------------------------------------
// Gönderici ACK başına kayıt (İZ-CC motor yarısı; mekanizma 3, 7, 8)
// ---------------------------------------------------------------------------------------------

/// [S1b · İZ-CC] Gönderici ACK başına kayıt tavanı (SR-AUDIT-001): 60 s ürün koşusunda ≈ 10 ACK/s
/// üst sınırıyla 600 kayıt; 1024 yeter. Dolunca en eski düşer.
pub const SENDER_ACK_TRACE_CAP: usize = 1024;

/// [S1b · İZ-CC] Göndericinin bir ACK işlendikten sonraki durumu (motor saati).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SenderAckRecord {
    pub at_ns: u64,
    /// Uçuş tavanı (`cc_window`, B; `cc` yoksa `u64::MAX`).
    pub ceiling_bytes: u64,
    pub inflight_bytes: u64,
    /// Hat korumasının gönderim tavanı (B/s, tel; koruma yoksa 0).
    pub pace_bps: u64,
    pub rtprop_ns: u64,
    /// Göndericinin kuyruk gecikmesi TAHMİNİ (`RttEstimator::queue_delay`; ns). Rölenin gerçek
    /// beklemesi değildir — o düzenekte ölçülür.
    pub qd_ns: u64,
    pub largest_acked: u64,
    /// Kanıt aralığının tabanı (bitmap ACK; yoksa `largest_acked`).
    pub evidence_base: u64,
    /// BBR kipi kodu (`cc::Mode as u8`; `cc` yoksa 255).
    pub bbr_mode: u8,
}

/// [S1b · İZ-CC] Gönderici ACK başına dağılımlar ve kayıt halkası.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SenderAckShape {
    /// Kuyruk gecikmesi tahmini (ns).
    pub qd_ns: Log2Hist,
    /// `largest − base` (kanıt aralığının boyu, seq).
    pub largest_minus_base: Log2Hist,
    pub records: DiagRing<SenderAckRecord>,
}

impl Default for SenderAckShape {
    fn default() -> Self {
        Self {
            qd_ns: Log2Hist::default(),
            largest_minus_base: Log2Hist::default(),
            records: DiagRing::new(SENDER_ACK_TRACE_CAP),
        }
    }
}

impl SenderAckShape {
    pub fn push(&mut self, r: SenderAckRecord) {
        self.qd_ns.add(r.qd_ns);
        self.largest_minus_base
            .add(r.largest_acked.saturating_sub(r.evidence_base));
        self.records.push(r);
    }
}

// ---------------------------------------------------------------------------------------------
// Hat koruması yoklama ve tavan değişimi (mekanizma 3)
// ---------------------------------------------------------------------------------------------

/// [S1b · YOKLAMA] Öncelikli birimin gönderici tarafı teyit gecikmesi eşiği (ns): PTT sınırı 1 s
/// (ürün kabulü `asym_product_outcome` PTT>1 s). Gönderici teyit anı alıcıdaki teslimden en az
/// bir dönüş yolu geç olduğundan bu sayaç alıcı ölçüsünün üst kestirimidir.
pub const PRIORITY_CONFIRM_SLOW_NS: u64 = 1_000_000_000;
/// [S1b · YOKLAMA] İlk iletim anı izlenen öncelikli birim tavanı (SR-AUDIT-001): 200 ms'lik PTT
/// demetiyle 1024 kayıt ≈ 200 s; [`PRIORITY_SENT_STALE_NS`] budamasıyla dolmaz.
pub const PRIORITY_SENT_CAP: usize = 1024;
/// [S1b · YOKLAMA] Bu süreden eski teyitsiz kayıt budanır ([`LineGuardDiag::priority_stale`]):
/// son tarihli (bırakılan) öncelikli birim hiç teyit almaz. PTT sınırının on katı.
pub const PRIORITY_SENT_STALE_NS: u64 = 10 * PRIORITY_CONFIRM_SLOW_NS;

/// [S1b · YOKLAMA] Hat korumasının tavan ve yoklama gözlemi (gönderici olay sonunda okur).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LineGuardDiag {
    /// Gönderim tavanının (B/s) değiştiği olay sayısı.
    pub pace_changes: u64,
    last_pace: Option<u64>,
    /// Öncelikli birimin teyidi > [`PRIORITY_CONFIRM_SLOW_NS`] sürdü: `[0]` yoklama yokken, `[1]`
    /// yoklama sürerken (teyit anında).
    pub priority_slow_confirms: [u64; 2],
    /// Öncelikli birimlerin teyit sayısı: `[0]` yoklama yokken, `[1]` yoklama sürerken.
    pub priority_confirms: [u64; 2],
    first_sent: BTreeMap<u64, u64>,
    /// Tavan yüzünden düşen ilk-iletim kaydı.
    pub sent_overflow: u64,
    /// [`PRIORITY_SENT_STALE_NS`]'ten uzun teyitsiz kalıp budanan öncelikli birim.
    pub priority_stale: u64,
}

impl LineGuardDiag {
    /// Olay sonunda tavan okundu.
    pub fn observe_pace(&mut self, pace_bps: u64) {
        if self.last_pace.is_some_and(|p| p != pace_bps) {
            self.pace_changes = self.pace_changes.saturating_add(1);
        }
        self.last_pace = Some(pace_bps);
    }

    /// Öncelikli birimin ilk iletimi.
    pub fn on_priority_sent(&mut self, unit_id: u64, now_ns: u64) {
        if self.first_sent.contains_key(&unit_id) {
            return;
        }
        let before = self.first_sent.len();
        self.first_sent
            .retain(|_, &mut at| now_ns.saturating_sub(at) <= PRIORITY_SENT_STALE_NS);
        let gone = (before - self.first_sent.len()) as u64;
        self.priority_stale = self.priority_stale.saturating_add(gone);
        if self.first_sent.len() >= PRIORITY_SENT_CAP {
            self.first_sent.pop_first();
            self.sent_overflow = self.sent_overflow.saturating_add(1);
        }
        self.first_sent.insert(unit_id, now_ns);
    }

    /// Birim teyit edildi; öncelikli ve ilk iletimi biliniyorsa gecikme sınıflanır.
    pub fn on_confirmed(&mut self, unit_id: u64, now_ns: u64, probing: bool) {
        let Some(sent) = self.first_sent.remove(&unit_id) else {
            return;
        };
        let i = usize::from(probing);
        self.priority_confirms[i] = self.priority_confirms[i].saturating_add(1);
        if now_ns.saturating_sub(sent) > PRIORITY_CONFIRM_SLOW_NS {
            self.priority_slow_confirms[i] = self.priority_slow_confirms[i].saturating_add(1);
        }
    }
}

/// [S1b] Göndericinin bütün teşhis sayaçları (`Sender::set_diag_counters`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SenderDiagCounters {
    /// Öncelikli şeridin (PTT, denetim, metin; `ForwardCopyRule::priority_below_id`) duruşları.
    pub stall_priority: StallGateCounters,
    /// Öbür işin (dosya, onarım sembolü) duruşları.
    pub stall_bulk: StallGateCounters,
    pub probes: ProbeBook,
    /// [BOŞ-HAT YENİDEN İLETİMİ] Kör süpürme kopyaları (`drain_idle_retransmit`): hedef = birimin
    /// ilk iletimi; tür ekseni yalnız 0.
    pub sweeps: ProbeBook,
    pub loss_timing: LossTimingCounters,
    pub ack_shape: SenderAckShape,
    pub line_guard: LineGuardDiag,
    /// Düzeneğin bildirdiği sonraki ACK türü (bir ACK'te tüketilir).
    pub(crate) next_ack_kind: Option<AckKindDiag>,
    /// İşlenen (boş olmayan) ACK sayısı.
    pub acks_seen: u64,
}

/// [S1b · DURUŞ] Bir sınıfın duruş sayaçlarının kopyalanabilir özeti.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StallSummary {
    pub ns_total: u64,
    pub ns_by_bit: [u64; STALL_BITS],
    pub ns_ceiling_only: u64,
    pub edges_total: u64,
    pub edges_by_bit: [u64; STALL_BITS],
    pub gate_ns_by_bit: [u64; STALL_BITS],
    pub pacing_gaps: u64,
    pub episode_overflow: u64,
}

impl StallGateCounters {
    /// Kopyalanabilir özet.
    #[must_use]
    pub fn summary(&self) -> StallSummary {
        StallSummary {
            ns_total: self.ns_total,
            ns_by_bit: self.ns_by_bit,
            ns_ceiling_only: self.ns_ceiling_only,
            edges_total: self.edges_total,
            edges_by_bit: self.edges_by_bit,
            gate_ns_by_bit: self.gate_ns_by_bit,
            pacing_gaps: self.pacing_gaps,
            episode_overflow: self.episodes.overflow(),
        }
    }
}

/// [S1b] Göndericinin sayaçlarının kopyalanabilir özeti (çalışma zamanı canlı aynası için;
/// halkalar ve histogram kovaları girmez).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SenderDiagSummary {
    pub stall_priority: StallSummary,
    pub stall_bulk: StallSummary,
    /// Prob: (toplam, gereksiz, yararlı, yararlı sonra asıl teyitli, ACK aralığında en çok).
    pub probes: (u64, u64, u64, u64, u64),
    /// Kör süpürme kopyası: (toplam, gereksiz, yararlı).
    pub sweeps: (u64, u64, u64),
    /// Kanıtlı delik ilan kovaları, ACK türleri toplanmış ([`DeclBucket`] sırasıyla).
    pub decl_buckets: [u64; DECL_BUCKETS],
    pub decl_unproven: [u64; 2],
    pub pace_changes: u64,
    pub priority_slow_confirms: [u64; 2],
    pub qd_max_ns: u64,
    pub largest_minus_base_max: u64,
    pub acks_seen: u64,
}

impl SenderDiagCounters {
    /// Kopyalanabilir özet.
    #[must_use]
    pub fn summary(&self) -> SenderDiagSummary {
        let mut decl = [0u64; DECL_BUCKETS];
        for row in &self.loss_timing.hist {
            for (d, v) in decl.iter_mut().zip(row) {
                *d = d.saturating_add(*v);
            }
        }
        SenderDiagSummary {
            stall_priority: self.stall_priority.summary(),
            stall_bulk: self.stall_bulk.summary(),
            probes: (
                ProbeBook::sum(&self.probes.total),
                ProbeBook::sum(&self.probes.unnecessary),
                ProbeBook::sum(&self.probes.useful),
                self.probes.useful_then_target_acked,
                self.probes.max_per_ack_interval,
            ),
            sweeps: (
                ProbeBook::sum(&self.sweeps.total),
                ProbeBook::sum(&self.sweeps.unnecessary),
                ProbeBook::sum(&self.sweeps.useful),
            ),
            decl_buckets: decl,
            decl_unproven: self.loss_timing.unproven,
            pace_changes: self.line_guard.pace_changes,
            priority_slow_confirms: self.line_guard.priority_slow_confirms,
            qd_max_ns: self.ack_shape.qd_ns.max,
            largest_minus_base_max: self.ack_shape.largest_minus_base.max,
            acks_seen: self.acks_seen,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Alıcı ACK başına şekil (mekanizma 7, 8, 9)
// ---------------------------------------------------------------------------------------------

/// [S1b · ALICI] ACK başına kayıt tavanı (SR-AUDIT-001): bütçeli ACK ≈ 5–9 s'de bir; 60 s
/// koşuda onlarca. 512 kayıt hızlı (bütçesiz) yolu da birkaç saniye kapsar.
pub const RX_ACK_TRACE_CAP: usize = 512;

/// [S1b · ALICI] Bir bitmap ACK emisyonu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RxAckRecord {
    pub at_ns: u64,
    /// `I_k`: önceki bitmap ACK emisyonundan bu yana (ns; ilk ACK'te 0).
    pub interval_ns: u64,
    /// `Y_k`: bu ACK'in yukarı yön hattına yol verdiği süre (ilk yol verme ertelemesinden
    /// emisyona; ns; yol vermediyse 0).
    pub yield_ns: u64,
    /// `l − b`: çerçevenin `largest − base` aralığı (seq).
    pub span: u64,
    /// Taban `largest − ACK_BITMAP_MAX_BITS`'e yükseltildi (kapsam kırpıldı).
    pub clipped: bool,
    /// Alarm ACK'i.
    pub alarm: bool,
    /// Oturumun ilk bütçeli ACK'i.
    pub first: bool,
}

/// [S1b · ALICI] Alıcının ACK şekli sayaçları (`Receiver::set_diag_ack_shape`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RxAckShape {
    pub interval_ns: Log2Hist,
    pub yield_ns: Log2Hist,
    pub span: Log2Hist,
    pub emitted: u64,
    pub clipped: u64,
    pub records: DiagRing<RxAckRecord>,
    pub(crate) last_emit_ns: Option<u64>,
    pub(crate) yield_since_ns: Option<u64>,
}

impl Default for RxAckShape {
    fn default() -> Self {
        Self {
            interval_ns: Log2Hist::default(),
            yield_ns: Log2Hist::default(),
            span: Log2Hist::default(),
            emitted: 0,
            clipped: 0,
            records: DiagRing::new(RX_ACK_TRACE_CAP),
            last_emit_ns: None,
            yield_since_ns: None,
        }
    }
}

impl RxAckShape {
    /// Yol verme ertelemesi (ilk erteleme anı tutulur).
    pub fn on_yield_deferred(&mut self, now_ns: u64) {
        self.yield_since_ns.get_or_insert(now_ns);
    }

    /// Bitmap ACK çıktı.
    pub fn on_emitted(&mut self, now_ns: u64, span: u64, clipped: bool, alarm: bool, first: bool) {
        let interval_ns = self.last_emit_ns.map_or(0, |l| now_ns.saturating_sub(l));
        let yield_ns = self
            .yield_since_ns
            .take()
            .map_or(0, |y| now_ns.saturating_sub(y));
        self.last_emit_ns = Some(now_ns);
        self.interval_ns.add(interval_ns);
        self.yield_ns.add(yield_ns);
        self.span.add(span);
        self.emitted = self.emitted.saturating_add(1);
        if clipped {
            self.clipped = self.clipped.saturating_add(1);
        }
        self.records.push(RxAckRecord {
            at_ns: now_ns,
            interval_ns,
            yield_ns,
            span,
            clipped,
            alarm,
            first,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;
    const SEC: u64 = 1_000_000_000;

    #[test]
    fn multi_attribution_keeps_total_when_the_ceiling_opens() {
        // Tavan ve hat birlikte kapalı 0–400 ms; 400 ms'de tavan açılır, hat 600 ms'e dek kapalı;
        // 600 ms'de emisyon.
        let mut c = StallGateCounters::default();
        c.observe(0, STALL_CEILING | STALL_LINE, true);
        c.observe(400 * MS, STALL_LINE, false);
        c.observe(600 * MS, STALL_LINE, true);
        assert_eq!(c.ns_total, 600 * MS);
        assert_eq!(c.ns_by_bit[0], 400 * MS, "tavan");
        assert_eq!(c.ns_by_bit[2], 600 * MS, "hat");
        assert_eq!(c.ns_ceiling_only, 0, "tavan hiç tek başına kapalı değildi");
        assert_eq!(c.edges_total, 1);
        assert_eq!(c.edges_by_bit[0], 1);
        assert_eq!(c.edges_by_bit[2], 1);
        // Karşı-olgu: aynı duruşun yalnız tavanla açıklandığı durum.
        let mut d = StallGateCounters::default();
        d.observe(0, STALL_CEILING, true);
        d.observe(600 * MS, STALL_CEILING, true);
        assert_eq!(d.ns_total, c.ns_total, "toplam duruş aynı");
        assert_eq!(d.ns_ceiling_only, 600 * MS, "yalnız tavan c'de düşer");
        let ep = c.episodes().iter().next().copied().expect("epizot");
        assert_eq!((ep.start_ns, ep.end_ns), (0, 600 * MS));
        assert_eq!(ep.union_mask, STALL_CEILING | STALL_LINE);
        assert_eq!(ep.ns_by_bit[0], 400 * MS);
        // Emisyon sonrası iş sürüyor: yeni aralık açık.
        assert!(c.open_episode().is_some());
    }

    #[test]
    fn pacing_gaps_are_not_stalls() {
        let mut c = StallGateCounters::default();
        let mut t = 0;
        while t <= 2_000 * MS {
            c.observe(t, STALL_LINE, t % (100 * MS) == 0);
            t += MS;
        }
        assert_eq!(c.ns_total, 0, "100 ms'de bir emisyon pacing'dir");
        assert_eq!(c.edges_total, 0);
        assert_eq!(c.pacing_gaps, 20);
        assert_eq!(
            c.gate_ns_by_bit[2],
            2_000 * MS,
            "kapı süresi ayrıca sayılır"
        );
    }

    #[test]
    fn tick_rate_does_not_scale_duration_or_edges() {
        // 0'daki emisyon tavanı doldurur (olay sonu maskesi tavan); 1 510 ms'deki ACK olayı tavanı
        // açar ve emisyon yapar. Aradaki tick'ler (1, 7, 10 ms) durumu değiştirmez.
        let ack_at = 1_510 * MS;
        let run = |tick: u64| {
            let mut c = StallGateCounters::default();
            c.observe(0, STALL_CEILING, true);
            let mut t = tick;
            while t < ack_at {
                c.observe(t, STALL_CEILING, false);
                t += tick;
            }
            c.observe(ack_at, STALL_LINE, true);
            (c.ns_total, c.edges_total, c.edges_by_bit, c.ns_ceiling_only)
        };
        assert_eq!(run(MS), run(7 * MS));
        assert_eq!(run(MS), run(10 * MS));
        assert_eq!(run(MS).0, ack_at);
        assert_eq!(run(MS).1, 1);
        assert_eq!(run(MS).3, ack_at);
    }

    #[test]
    fn episode_ring_overflow_is_counted() {
        let mut c = StallGateCounters::with_cap(2);
        for k in 0..5u64 {
            c.observe(k * SEC, STALL_TOKEN, true);
            c.observe(k * SEC + 500 * MS, 0, false);
        }
        assert_eq!(c.episodes().len(), 2);
        assert_eq!(c.episodes().overflow(), 3, "taşan kayıt sayılmadı");
        assert_eq!(c.edges_total, 5, "sayaçlar halkadan bağımsız");
    }

    #[test]
    fn probe_classification_unnecessary_useful_and_late() {
        let mut b = ProbeBook::default();
        b.on_probe(10, 3, ProbeKind::InflightTarget as usize, true);
        b.on_probe(11, 4, ProbeKind::NewData as usize, false);
        b.on_probe(12, 5, ProbeKind::ArqHead as usize, false);
        // ACK: hedef 3 teyitli (gereksiz), prob 11 teyitli hedef 4 değil (yararlı).
        b.on_ack(&[3, 11]);
        assert_eq!(b.unnecessary[0][ProbeKind::InflightTarget as usize], 1);
        assert_eq!(b.useful[1][ProbeKind::NewData as usize], 1);
        assert_eq!(b.open_len(), 1);
        assert_eq!(b.max_per_ack_interval, 3);
        // Geç asıl: hedef 4 sonradan teyit.
        b.on_ack(&[4]);
        assert_eq!(b.useful_then_target_acked, 1);
        assert_eq!(ProbeBook::sum(&b.total), 3);
        assert_eq!(b.since_ack, 0);
        // Açık kalan (12 → 5): ikisi de uçuştan teyitsiz çıktı.
        b.prune(&[12]);
        assert_eq!(b.open_len(), 1, "prob uçuşta: açık");
        b.prune(&[]);
        assert_eq!(b.open_len(), 0);
        assert_eq!(b.unresolved, 1);
    }

    #[test]
    fn probe_open_overflow_is_counted() {
        let mut b = ProbeBook::with_cap(2);
        for s in 0..4 {
            b.on_probe(100 + s, s, 0, false);
        }
        assert_eq!(b.open_len(), 2);
        assert_eq!(b.open_overflow, 2);
    }

    #[test]
    fn declaration_buckets() {
        let mut l = LossTimingCounters::default();
        // ACK 1 (ilk) 1000 ms'de delik 5, 6, 7 kanıtlar; 5 aynı ACK'te ilan.
        l.begin_ack();
        l.on_holes(&[5, 6, 7], 1000 * MS, AckKindDiag::First);
        l.on_declared(5, 1000 * MS);
        l.end_ack();
        // Aynı now_ns'te PTO: 6.
        l.on_declared(6, 1000 * MS);
        // Sonraki PTO: 7 değil; 7 sonraki ACK'te.
        l.begin_ack();
        l.on_declared(7, 1500 * MS);
        l.end_ack();
        // Kanıtsız PTO ilanı.
        l.on_declared(99, 1600 * MS);
        let f = AckKindDiag::First as usize;
        assert_eq!(l.hist[f][DeclBucket::SameAck as usize], 1);
        assert_eq!(l.hist[f][DeclBucket::SamePtoInstant as usize], 1);
        assert_eq!(l.hist[f][DeclBucket::LaterAck as usize], 1);
        assert_eq!(l.unproven, [0, 1]);
        // Sonraki PTO kovası ve dolan delik.
        l.begin_ack();
        l.on_holes(&[20, 21], 2000 * MS, AckKindDiag::Planned);
        l.end_ack();
        l.on_declared(20, 2001 * MS);
        l.begin_ack();
        l.on_acked(&[21]);
        l.end_ack();
        assert_eq!(
            l.hist[AckKindDiag::Planned as usize][DeclBucket::LaterPto as usize],
            1
        );
        assert_eq!(l.holes_filled, 1);
        assert_eq!(l.open_proofs(), 0);
        // Emekli delik: sonraki ACK'in kümesinde yok.
        l.begin_ack();
        l.on_holes(&[30, 31], 3000 * MS, AckKindDiag::Planned);
        l.end_ack();
        l.begin_ack();
        l.on_holes(&[31], 3500 * MS, AckKindDiag::Planned);
        l.end_ack();
        assert_eq!(l.holes_retired, 1);
        assert_eq!(l.open_proofs(), 1);
    }

    #[test]
    fn rx_yield_time_is_the_yielding_ack_y_k() {
        let mut r = RxAckShape::default();
        r.on_emitted(1000 * MS, 10, false, false, true);
        r.on_yield_deferred(6000 * MS);
        r.on_yield_deferred(6200 * MS); // ilk erteleme anı korunur
        r.on_emitted(6700 * MS, 200, true, false, false);
        r.on_emitted(9000 * MS, 50, false, true, false);
        let recs: Vec<RxAckRecord> = r.records.iter().copied().collect();
        assert_eq!(recs[0].interval_ns, 0);
        assert_eq!(recs[1].interval_ns, 5700 * MS);
        assert_eq!(
            recs[1].yield_ns,
            700 * MS,
            "yol veren ACK'in Y_k'si yol verme süresi"
        );
        assert_eq!(recs[2].yield_ns, 0, "yol vermeyen ACK");
        assert_eq!(r.clipped, 1);
        assert_eq!(r.emitted, 3);
    }

    #[test]
    fn log2_buckets() {
        assert_eq!(Log2Hist::bucket_of(0), 0);
        assert_eq!(Log2Hist::bucket_of(1), 1);
        assert_eq!(Log2Hist::bucket_of(2), 2);
        assert_eq!(Log2Hist::bucket_of(3), 2);
        assert_eq!(Log2Hist::bucket_of(u64::MAX), LOG2_BUCKETS - 1);
    }

    #[test]
    fn line_guard_diag_pace_changes_and_slow_confirms() {
        let mut g = LineGuardDiag::default();
        g.observe_pace(12_500);
        g.observe_pace(12_500);
        g.observe_pace(6_248);
        g.observe_pace(9_000);
        assert_eq!(g.pace_changes, 2);
        g.on_priority_sent(1, 0);
        g.on_priority_sent(1, 50 * MS); // ilk iletim korunur
        g.on_priority_sent(2, 0);
        g.on_confirmed(1, 1_200 * MS, true);
        g.on_confirmed(2, 400 * MS, false);
        g.on_confirmed(3, 400 * MS, false); // bilinmeyen birim sayılmaz
        assert_eq!(g.priority_slow_confirms, [0, 1]);
        assert_eq!(g.priority_confirms, [1, 1]);
    }
}
