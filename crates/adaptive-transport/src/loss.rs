//! TV-LOSS: loss detection (engine §5). loss = RECOVERY sinyali, RATE sinyali DEĞİL
//! (INV-RATE-1). Packet-threshold (K=3 [STD:BBR/QUIC RFC 9002]) + time-threshold
//! (9/8·srtt [STD], min_delay [CAL] parametre). loss_pre_fec (recovery ÖNCESİ) ve
//! residual_loss (recovery SONRASI) ayrı sayaçlar.
//!
//! Clean-arch: [`LossDetector`] trait = port (füzyon §8.4 bunun üzerinden loss_pre_fec
//! okuyacak); [`ThresholdLossDetector`] = RFC 9002-türevi adapter. FEC/ARQ execution
//! (§9/§10) + W_loss sliding window (§5 [CAL]) sonraki adımlarda.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

/// Packet-threshold K [STD:BBR/QUIC RFC 9002 = 3].
pub const PACKET_THRESHOLD: u64 = 3;
/// [TUR-2a D-1/3] Ledger + sent-pencere kayıt tavanı [CAL] — SR-AUDIT-001 bounded
/// (tombstone MAX'la aynı aile; en-eski-önce eviction + audit sayacı).
pub const LEDGER_MAX: usize = 4096;
/// Time-threshold pay [STD:RFC 9002 = 9].
pub const TIME_THRESH_NUM: u64 = 9;
/// Time-threshold payda [STD:RFC 9002 = 8].
pub const TIME_THRESH_DEN: u64 = 8;

/// Packet-threshold: `largest_acked − seq ≥ k` (RFC 9002 §6.1.1). K altı = reorder
/// (bekle), K üstü = kayıp.
#[must_use]
pub fn packet_threshold_lost(seq: u64, largest_acked: u64, k: u64) -> bool {
    largest_acked.saturating_sub(seq) >= k
}

/// Time-threshold: `elapsed > max(num/den·srtt, min_delay)` (RFC 9002 §6.1.2; §5).
/// `min_delay` [CAL] parametre — reordering tail + tiny-srtt koruması.
#[must_use]
pub fn time_threshold_lost(
    elapsed: Duration,
    srtt: Duration,
    min_delay: Duration,
    num: u64,
    den: u64,
) -> bool {
    // [CC-PORT düzeltmesi] `>=`: vade (`next_time_loss_deadline_ns` = send + eşik) geldiğinde
    // kayıp İLAN EDİLİR. Eskiden `>` idi: `now == send + eşik` anında vade gelmiş ama ilan yok →
    // cold-start adaptörünün faz-3 döngüsü aynı vadeyi yeniden kurup dönüyordu (hosted CI,
    // `--all-features`: "faz-3 due-döngüsü ilerleme-kaybı"). Eski motorda EAI tabanı ns-hassas
    // olduğundan eşitlik pratikte görülmüyordu; portun 1 ms tabanıyla görüldü. E2a m1 sözleşmesi
    // (uyanış = send + eşik, uyanışta ilan; KK-M1-04) bu yönle tutarlıdır.
    elapsed >= scale_duration(srtt, num, den).max(min_delay)
}

fn scale_duration(d: Duration, num: u64, den: u64) -> Duration {
    let ns = d.as_nanos() * u128::from(num) / u128::from(den);
    Duration::from_nanos(ns as u64)
}

/// [PERSIST] Spurious-yaş halkası boyu (bounded; SR-AUDIT-001). 32: `[u64; N]` için `Default`
/// türetilebilir üst sınır; Q95 için rank 31 → yeterli çözünürlük.
pub const SPURIOUS_AGE_RING: usize = 32;

/// [FEC-RISK v2] Spekülatif kolun girdileri (bkz. [`ThresholdLossDetector::fec_loss_risk_split`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RiskSplit {
    /// Yaş-ağırlıklı Suspected + Confirmed (ppm) — anlık risk.
    pub instant_ppm: u64,
    /// Yalnız ≥ persist_min yaşamış Suspected + Confirmed (ppm) — kalıcı risk.
    pub persistent_ppm: u64,
    /// Penceredeki Spurious birim / tüm olay birimleri (per-mille) — reorder baskısı.
    pub reorder_pressure_permille: u32,
    /// reorder_pressure'ın paydası (küçük-n koruması için).
    pub declared_units: u64,
    /// [EVIDENCE] Ham kanıt kütlesi = paydanın KENDİSİ (`sent_window_units`): rolling W_loss
    /// penceresinde GÖNDERİLMİŞ birimler. Fate'i henüz bilinmeyen (in-flight) birimleri de
    /// İÇERİR; olay üretmiş birimler `declared_units`'tir. Dönüştürülmez, tabanlanmaz.
    pub sent_window_units: u64,
}

/// [FEC-RISK] `Suspected` bir olayın, YAŞINA göre "gerçekten kayıp" güven ağırlığı (per-mille).
///
/// **KALİBRE EDİLMEMİŞ — deneysel.** Bu eğrinin doğru şekli ölçümle belirlenecek; şimdilik
/// basamak fonksiyonu, `[CAL]`. Spec'e YAZILMADI (ölçüm öncesi normatifleştirme yasak).
///
/// Yaş srtt'ye oranlanır: bir paketin geç gelmesi için gereken süre kanalın turudur, bant
/// genişliği değil. Bu ayrım kasıtlıdır — bant çökmesi kayıp KANITI değildir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuspectConfidence {
    /// `age < q25_num/q25_den × srtt` iken ağırlık (per-mille).
    pub w_lt_quarter: u32,
    /// `age < srtt/2` iken ağırlık.
    pub w_lt_half: u32,
    /// `age < srtt` iken ağırlık.
    pub w_lt_one: u32,
    /// `age >= srtt` (ama henüz Confirmed değil) iken ağırlık.
    pub w_ge_one: u32,
}

impl Default for SuspectConfidence {
    /// İlk deneysel şekil (`[CAL]`, kalibre EDİLMEMİŞ): 0.20 / 0.40 / 0.70 / 0.70.
    ///
    /// `age ≥ srtt` bandı `w_lt_one` ile aynı tutulur: olay orada zaten confirm ufkuna doğru
    /// yaşlanıyordur ve onay geldiğinde 1.0'a çıkar. Aradaki bandı 1.0'a çekmek, onay
    /// semantiğini arka kapıdan taklit etmek olurdu.
    fn default() -> Self {
        Self {
            w_lt_quarter: 200,
            w_lt_half: 400,
            w_lt_one: 700,
            w_ge_one: 700,
        }
    }
}

impl SuspectConfidence {
    /// Yaş → ağırlık (per-mille). `srtt_ns > 0` çağıran tarafından garanti edilir.
    #[must_use]
    pub fn for_age(self, age_ns: u64, srtt_ns: u64) -> u32 {
        // Tamsayı karşılaştırma: 4×age < srtt  ⟺  age < srtt/4 (bölme yok, taşma yok).
        if age_ns.saturating_mul(4) < srtt_ns {
            self.w_lt_quarter
        } else if age_ns.saturating_mul(2) < srtt_ns {
            self.w_lt_half
        } else if age_ns < srtt_ns {
            self.w_lt_one
        } else {
            self.w_ge_one
        }
    }
}

fn ratio_ppm(num: u64, den: u64) -> u64 {
    if den == 0 {
        return 0;
    }
    (u128::from(num) * 1_000_000 / u128::from(den)) as u64
}

/// Loss detection port (clean-arch). Füzyon (§8.4) `loss_pre_fec`'i buradan okur;
/// loss sayaçları send_rate'e GİRMEZ (INV-RATE-1).
pub trait LossDetector {
    /// Paket gönderimini kaydet.
    fn on_sent(&mut self, seq: u64, send_ns: u64, units: u64);
    /// ACK işle; yeni packet-threshold kayıplarını (artan seq) döner.
    /// [TUR-2a] `now_ns`: ledger ilan-damgası (Suspected) + un-loss tespiti için;
    /// geri-alınan seq'ler [`ThresholdLossDetector::take_unlossed`] ile drain edilir.
    fn on_ack(&mut self, acked: &[u64], now_ns: u64) -> Vec<u64>;
    /// Time-threshold kayıplarını `now`da ilan et; yeni-kayıp seq'leri döner.
    /// [TUR-1b D-1/2] `cadence_floor` = beklenen-ACK-aralığı türevi dinamik taban:
    /// eşik = max(num/den·srtt, min_delay, cadence_floor) — eşiğin saati elapsed'in
    /// içindeki ACK-bekleme sınıfını da temsil eder (ZM-4).
    fn detect_time_losses(
        &mut self,
        now_ns: u64,
        srtt: Duration,
        cadence_floor: Duration,
    ) -> Vec<u64>;
    /// Recovery sonrası kurtarılamayan birim bildir (residual_loss'u besler).
    fn on_unrecovered(&mut self, units: u64);
    /// loss_pre_fec = lost/sent (ppm; recovery ÖNCESİ).
    fn loss_pre_fec_ppm(&self) -> u64;
    /// residual_loss = unrecovered/sent (ppm; recovery SONRASI).
    fn residual_loss_ppm(&self) -> u64;
}

/// Loss detector yapılandırması.
#[derive(Debug, Clone, Copy)]
pub struct LossConfig {
    /// K [STD:3].
    pub packet_threshold: u64,
    /// Time-threshold pay [STD:9].
    pub time_num: u64,
    /// Time-threshold payda [STD:8].
    pub time_den: u64,
    /// min_delay [CAL] parametre (default = RFC kGranularity ~1ms floor).
    pub min_delay: Duration,
}

impl Default for LossConfig {
    fn default() -> Self {
        Self {
            packet_threshold: PACKET_THRESHOLD,
            time_num: TIME_THRESH_NUM,
            time_den: TIME_THRESH_DEN,
            min_delay: Duration::from_millis(1),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Sent {
    send_ns: u64,
    units: u64,
    /// [ACK-BITMAP · ölçüm prototipi] Bir ACK'in kanıt aralığı bu seq'i kapsadı ve teyit etmedi
    /// (negatif kanıt). Yalnız kanıt kipinde okunur.
    evidenced: bool,
}

/// [TUR-2a D-1/3] Loss olay-ledger durumu: kayıp bir OLAY değil HİPOTEZ — geç kanıtla çürüyebilir.
/// `Suspected → Confirmed | Spurious`; pencere-dışına yaşlanan olay ledger'dan düşer (Expired).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerState {
    /// İlan edildi; un-loss ufku (confirm_age) içinde geç-ACK'le çürüyebilir.
    Suspected,
    /// Ufuk kanıtsız geçti → pencere-içi loss_ppm'e sayılır.
    Confirmed,
    /// Geç-ACK geldi → GERİ-ALINDI (un-loss); loss_ppm'e SAYILMAZ.
    Spurious,
}

/// Ledger kaydı (declared_ns artan sırada tutulur — pencere budaması front'tan).
#[derive(Debug, Clone, Copy)]
struct LossEvent {
    seq: u64,
    units: u64,
    declared_ns: u64,
    state: LedgerState,
}

/// RFC 9002-türevi packet/time-threshold loss detector ([`LossDetector`] adapter).
#[derive(Debug, Clone, Default)]
pub struct ThresholdLossDetector {
    cfg: LossConfig,
    inflight: BTreeMap<u64, Sent>,
    largest_acked: u64,
    have_acked: bool,
    sent_units: u64,
    lost_units: u64,
    diag_confirmed_total: u64,
    /// [FEC-RISK ENSTRÜMAN] İlk `Suspected` ilanının anı (ns, 0 = hiç). Kayıp KUŞKUSUNUN
    /// ilk anı — FEC'in en erken tepki verebileceği zaman tabanı.
    diag_t_first_suspected_ns: u64,
    /// [FEC-RISK ENSTRÜMAN] İlk `Suspected → Confirmed` geçişinin anı (ns, 0 = hiç).
    diag_t_first_confirmed_ns: u64,
    /// [PERSIST] Un-loss anındaki olay yaşları (declared→Spurious), bounded halka. Reorder
    /// ömrünün ÖLÇÜLEN dağılımı; öğrenilen persistence ufkunun tek kaynağı. Gerçek kayıp asla
    /// Spurious olmadığından bu dağılıma karışmaz.
    spurious_ages: [u64; SPURIOUS_AGE_RING],
    spurious_age_len: usize,
    spurious_age_idx: usize,
    diag_tick_count: u64,
    diag_first_tick_ns: u64,
    diag_last_tick_ns: u64,
    diag_max_susp_age_ns: u64,
    diag_confirm_threshold_ns: u64,
    diag_expire_threshold_ns: u64,
    unrecovered_units: u64,
    // ── [TUR-2a D-1/3, D-1/5] olay-ledger + pencere-türetimli loss_ppm ──
    events: VecDeque<LossEvent>, // declared_ns artan; LEDGER_MAX bounded
    sent_window: VecDeque<Sent>, // pencere-içi gönderimler (payda); LEDGER_MAX bounded
    sent_window_units: u64,      // payda toplamı (O(1))
    unlossed: Vec<u64>,          // son on_ack'te Spurious'a dönen seq'ler (sender drain'ler)
    spurious_units_total: u64,   // audit: toplam geri-alınan birim
    ledger_evicted_total: u64,   // audit: kapasite-eviction (SR-AUDIT-001)
    packet_thresh_dyn: u64,      // 0 = cfg.packet_threshold; sender adaptif k yazar [TUR-2a]
    /// [ACK-BITMAP · ölçüm prototipi] Kanıt aralığı taşıyan ilk ACK'ten itibaren açık: paket ve
    /// zaman eşiği yalnız `Sent::evidenced` seq'lere uygulanır (aralık dışı = bilinmiyor). Kapalıyken
    /// (her 0x14 oturumu) bugünkü kural bit-aynı.
    evidence_mode: bool,
    /// [ACK-BITMAP · KAPSAM-BOŞLUĞU] Alınan kanıt aralıklarının kesintisiz kapsadığı en büyük seq
    /// (`None` = henüz kanıt yok). Yeni aralığın alt ucu bunun üstündeyse aradaki seq'ler hiçbir
    /// alınan ACK'te görünmedi ve alıcı onları bir daha bildirmeyecek (taban yalnız ilerler).
    evidence_covered_hi: Option<u64>,
    /// [ACK-BITMAP · KAPSAM-BOŞLUĞU] Bu kuralla eşiğe açılan teyitsiz kayıt sayısı (gözlem).
    evidence_orphaned: u64,
}

impl ThresholdLossDetector {
    /// Default config ([STD] K=3, 9/8; min_delay 1ms).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Verilen config ile.
    #[must_use]
    pub fn with_config(cfg: LossConfig) -> Self {
        Self {
            cfg,
            ..Self::default()
        }
    }

    /// Toplam gönderilen birim.
    #[must_use]
    pub fn sent_units(&self) -> u64 {
        self.sent_units
    }
    /// Kayıp ilan edilen toplam birim (recovery öncesi).
    #[must_use]
    pub fn lost_units(&self) -> u64 {
        self.lost_units
    }
    /// Kurtarılamayan toplam birim (recovery sonrası).
    #[must_use]
    pub fn unrecovered_units(&self) -> u64 {
        self.unrecovered_units
    }

    // ── [TUR-2a D-1/3, D-1/5] ledger API'si (inherent — sender somut tipi tutar) ──

    /// Kayıp-ilanını ledger'a Suspected olarak yazar (bounded; en-eski-önce eviction + audit).
    fn declare(&mut self, seq: u64, units: u64, declared_ns: u64) {
        if self.diag_t_first_suspected_ns == 0 {
            self.diag_t_first_suspected_ns = declared_ns;
        }
        if self.events.len() >= LEDGER_MAX {
            self.events.pop_front();
            self.ledger_evicted_total += 1;
        }
        self.events.push_back(LossEvent {
            seq,
            units,
            declared_ns,
            state: LedgerState::Suspected,
        });
    }

    /// Son `on_ack`'te GERİ-ALINAN (Spurious) seq'leri boşaltır — sender pending-retransmit
    /// iptali + `note_spurious` kablosu + kol-1 RTT adayı için tüketir.
    pub fn take_unlossed(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.unlossed)
    }

    /// Görülen en yüksek acked seq (un-loss'ta gözlenen-reorder mesafesi = largest − seq).
    #[must_use]
    pub fn largest_acked(&self) -> Option<u64> {
        self.have_acked.then_some(self.largest_acked)
    }

    /// [TUR-2a] Adaptif packet-threshold: sender `max(K, ρ×recent_max_reorder)` yazar
    /// (spurious görüldükçe yükselir — §9.3 nihayet kablolandı). 0 = cfg default.
    pub fn set_packet_threshold(&mut self, k: u64) {
        self.packet_thresh_dyn = k;
    }

    /// Ledger bakımı: pencere-dışı olay/gönderim düşer (Expired); un-loss ufku (`confirm_age`)
    /// kanıtsız geçen Suspected → Confirmed. Deterministik (ADR-17); saat-sınıfı: her iki eşik
    /// de kanal-türevi (W_loss = K_wl×ack_epoch; confirm_age = cadence-taban) — ZM-2/ZM-3.
    pub fn ledger_tick(&mut self, now_ns: u64, w_loss: Duration, confirm_age: Duration) {
        let cutoff = now_ns.saturating_sub(w_loss.as_nanos() as u64);
        while self.events.front().is_some_and(|e| e.declared_ns < cutoff) {
            self.events.pop_front(); // Expired — loss_ppm'den doğal decay (ratchet ölümü)
        }
        while self.sent_window.front().is_some_and(|s| s.send_ns < cutoff) {
            let s = self.sent_window.pop_front().expect("front var");
            self.sent_window_units = self.sent_window_units.saturating_sub(s.units);
        }
        let conf_ns = confirm_age.as_nanos() as u64;
        // [TEŞHİS] Confirm hiç ateşlemediğinde sebep üç adaydan biridir: olaylar genç · eşik
        // ulaşılamaz · tick geç. `diag_max_susp_age_ns` (en yaşlı Suspected) ile `conf_ns`
        // yan yana okunmadan bu ayrım YAPILAMAZ.
        self.diag_tick_count += 1;
        if self.diag_first_tick_ns == 0 {
            self.diag_first_tick_ns = now_ns;
        }
        self.diag_last_tick_ns = now_ns;
        self.diag_confirm_threshold_ns = conf_ns;
        self.diag_expire_threshold_ns = w_loss.as_nanos() as u64;
        for e in &mut self.events {
            let age = now_ns.saturating_sub(e.declared_ns);
            if e.state == LedgerState::Suspected {
                self.diag_max_susp_age_ns = self.diag_max_susp_age_ns.max(age);
            }
            if e.state == LedgerState::Suspected && age >= conf_ns {
                e.state = LedgerState::Confirmed;
                self.diag_confirmed_total += 1;
                if self.diag_t_first_confirmed_ns == 0 {
                    self.diag_t_first_confirmed_ns = now_ns;
                }
            }
        }
    }

    /// [D-1/3] Pencere-türetimli loss oranı: `Confirmed_units / pencere-içi-gönderim` (ppm).
    /// Spurious SAYILMAZ (un-loss); pencere-dışı olay düşer → monoton ratchet YAPISAL biter.
    #[must_use]
    pub fn loss_windowed_ppm(&self) -> u64 {
        let confirmed: u64 = self
            .events
            .iter()
            .filter(|e| e.state == LedgerState::Confirmed)
            .map(|e| e.units)
            .sum();
        ratio_ppm(confirmed, self.sent_window_units)
    }

    /// [PERSIST] Ölçülen spurious (reorder) yaşlarının `q_permille` quantile'ı (ns); örnek yoksa
    /// `None`. Deterministik: bounded halkanın kopyası sıralanır, rank = ceil(len·q) (ADR-17).
    /// Küçük n'de üst quantile ≈ maksimum → ihtiyatlı (daha uzun ufuk = daha az yanlış L2).
    #[must_use]
    pub fn spurious_age_quantile(&self, q_permille: u32) -> Option<u64> {
        let len = self.spurious_age_len;
        if len == 0 {
            return None;
        }
        let mut buf = [0u64; SPURIOUS_AGE_RING];
        buf[..len].copy_from_slice(&self.spurious_ages[..len]);
        buf[..len].sort_unstable();
        let q = u64::from(q_permille.min(1000));
        let rank = ((len as u64 * q).div_ceil(1000)).clamp(1, len as u64);
        Some(buf[rank as usize - 1])
    }

    /// [PERSIST] Halkadaki spurious-yaş örneği sayısı (≤ [`SPURIOUS_AGE_RING`]).
    #[must_use]
    pub fn spurious_age_samples(&self) -> usize {
        self.spurious_age_len
    }

    /// [FEC-RISK v2] Spekülatif kolun ÜÇ girdisi tek geçişte — instant · persistent · reorder.
    ///
    /// Neden tek sayı yetmiyor (ölçüldü, A2 vs kısa-akış): saf reorder'da instant risk tepesi
    /// 195k ppm'e çıkarken %20 gerçek kayıpta ~180k — yani `risk > X → FEC` biçimindeki HER
    /// tek-eşik kural reorder'ı kayıp sanar. Ayrım BÜYÜKLÜKTE değil, ZAMANDA: gerçek kayıp gap'i
    /// yaşamaya devam eder (yaşlanır → Confirmed); reorder gap'i kısa sürede dolar (→ Spurious).
    ///
    /// * `instant_ppm`    — [`Self::fec_loss_risk_ppm`] ile aynı (yaş-ağırlıklı Suspected + Confirmed)
    /// * `persistent_ppm` — YALNIZ `age ≥ persist_min` yaşamış Suspected (tam ağırlık) + Confirmed;
    ///   `persist_min = srtt × persist_srtt_permille / 1000`. Reorder'ı elemek için kullanılır.
    /// * `reorder_pressure_permille` — pencerede `Spurious` birim / tüm olay birimleri. "Son
    ///   gördüğüm gap'lerin ne kadarı sonradan doldu?" Bir DISCOUNT'tur, veto değil.
    /// * `declared_units` — reorder_pressure'ın paydası; küçük-n koruması çağıranda.
    ///
    /// Payda ve pencere kanonikle AYNI; ek depolama YOK (Spurious olaylar zaten deque'te kalır).
    /// `srtt_ns == 0` → Suspected'a güven verilmez, persistent = Confirmed'a eşit.
    #[must_use]
    pub fn fec_loss_risk_split(
        &self,
        now_ns: u64,
        srtt_ns: u64,
        weights: SuspectConfidence,
        persist_min_ns: u64,
    ) -> RiskSplit {
        let mut inst_milli: u128 = 0;
        let mut pers_units: u128 = 0;
        let mut spur_units: u64 = 0;
        let mut all_units: u64 = 0;
        for e in &self.events {
            all_units = all_units.saturating_add(e.units);
            match e.state {
                LedgerState::Confirmed => {
                    inst_milli += u128::from(e.units) * 1000;
                    pers_units += u128::from(e.units);
                }
                LedgerState::Spurious => spur_units = spur_units.saturating_add(e.units),
                LedgerState::Suspected => {
                    if srtt_ns != 0 {
                        let age = now_ns.saturating_sub(e.declared_ns);
                        inst_milli +=
                            u128::from(e.units) * u128::from(weights.for_age(age, srtt_ns));
                        if age >= persist_min_ns {
                            pers_units += u128::from(e.units);
                        }
                    }
                }
            }
        }
        let den = u128::from(self.sent_window_units);
        let to_ppm = |num_milli: u128| -> u64 {
            if den == 0 {
                0
            } else {
                u64::try_from(num_milli * 1_000_000 / (den * 1000)).unwrap_or(u64::MAX)
            }
        };
        RiskSplit {
            instant_ppm: to_ppm(inst_milli),
            persistent_ppm: to_ppm(pers_units * 1000),
            reorder_pressure_permille: if all_units == 0 {
                0
            } else {
                u32::try_from(u128::from(spur_units) * 1000 / u128::from(all_units)).unwrap_or(1000)
            },
            declared_units: all_units,
            sent_window_units: self.sent_window_units,
        }
    }

    /// [FEC-RISK] **FEC'e özgü kayıp-RİSKİ** (ppm) — kanonik kayıptan AYRI bir okuma.
    ///
    /// İki farklı soru vardır ve aynı sayıyla cevaplanamaz:
    /// * ARQ: *"Bu paketin kaybolduğundan yeterince EMİN miyim?"* → [`Self::loss_windowed_ppm`]
    ///   (yalnız `Confirmed`; reorder'ı bekler, çünkü gereksiz retransmit pahalıdır)
    /// * FEC: *"Parity ekleyecek vaktim varken ŞU AN ne kadar kayıp riski var?"* → bu fonksiyon
    ///
    /// FEC kararı blok tele çıkarken verilmek ZORUNDA. Bir şüphenin onaya dönmesini beklemek
    /// sinyali birden çok RTT geciktirir ve kısa akışlarda tahmin tamamen işe yaramaz hâle gelir.
    ///
    /// Ağırlıklandırma: `Confirmed` = 1.0, `Spurious` = 0.0, `Suspected` = yaşına göre kısmi
    /// güven (srtt'ye oranlı; `weights` ile verilir). Geç ACK gelince olay `Spurious` olur ve
    /// katkısı KENDİLİĞİNDEN sıfırlanır — yani tahmin kendi hatasını düzeltir.
    ///
    /// Payda kanonik metrikle AYNI (`sent_window_units`), pencere AYNI rolling `W_loss`
    /// penceresidir — ayrı/sınırsız bir tarihçe tutulmaz.
    ///
    /// `srtt_ns == 0` (henüz ölçüm yok) → `Suspected` olaylara güven verilmez; yalnız `Confirmed`
    /// sayılır, yani sonuç kanonik metrikle ÖZDEŞ olur. Ölçüm yokken risk uydurulmaz.
    #[must_use]
    pub fn fec_loss_risk_ppm(&self, now_ns: u64, srtt_ns: u64, weights: SuspectConfidence) -> u64 {
        let mut num_milli: u128 = 0; // birim × 1000 (tamsayı; RNG/float yok — ADR-17)
        for e in &self.events {
            let w = match e.state {
                LedgerState::Confirmed => 1000,
                LedgerState::Spurious => 0,
                LedgerState::Suspected => {
                    if srtt_ns == 0 {
                        0
                    } else {
                        weights.for_age(now_ns.saturating_sub(e.declared_ns), srtt_ns)
                    }
                }
            };
            num_milli += u128::from(e.units) * u128::from(w);
        }
        if self.sent_window_units == 0 {
            return 0;
        }
        let ppm = num_milli * 1_000_000 / (u128::from(self.sent_window_units) * 1000);
        u64::try_from(ppm).unwrap_or(u64::MAX)
    }

    /// [TEŞHİS] Ledger iç durumu: `(lost_units, events_len, suspected_units, confirmed_units,
    /// sent_window_units)`. `loss_windowed_ppm` sıfır geldiğinde "hiç olay yok" · "hepsi
    /// Suspected'ta takılı" · "payda sıfır" birbirinden ancak bu ayrımla ayrılır — tek bir
    /// sıfır üç FARKLI arızayı gizler.
    #[must_use]
    pub fn diag_ledger_internals(&self) -> (u64, u64, u64, u64, u64) {
        let mut susp = 0;
        let mut conf = 0;
        for e in &self.events {
            match e.state {
                LedgerState::Suspected => susp += e.units,
                LedgerState::Confirmed => conf += e.units,
                LedgerState::Spurious => {}
            }
        }
        (
            self.lost_units,
            self.events.len() as u64,
            susp,
            conf,
            self.sent_window_units,
        )
    }

    /// [TEŞHİS] Confirm-yolu: `(confirmed_total, max_suspected_age_ns, confirm_threshold_ns,
    /// expire_threshold_ns)`.
    #[must_use]
    pub fn diag_confirm_path(&self) -> (u64, u64, u64, u64) {
        (
            self.diag_confirmed_total,
            self.diag_max_susp_age_ns,
            self.diag_confirm_threshold_ns,
            self.diag_expire_threshold_ns,
        )
    }

    /// [TEŞHİS] Tick kapsamı: `(tick_count, tick_span_ns)`. Confirm eşiği koşunun AKTİF
    /// tick penceresinden uzunsa hiçbir olay o eşiğe ULAŞAMAZ — bu ayrım tick kapsamı
    /// görünmeden yapılamaz.
    #[must_use]
    pub fn diag_tick_span(&self) -> (u64, u64) {
        (
            self.diag_tick_count,
            self.diag_last_tick_ns
                .saturating_sub(self.diag_first_tick_ns),
        )
    }

    /// [FEC-RISK ENSTRÜMAN] `(t_first_suspected_ns, t_first_confirmed_ns)`; 0 = hiç olmadı.
    /// Aradaki fark, kanonik kayıp sinyalinin ÖLÜ ZAMANIDIR.
    #[must_use]
    pub fn diag_first_loss_times(&self) -> (u64, u64) {
        (
            self.diag_t_first_suspected_ns,
            self.diag_t_first_confirmed_ns,
        )
    }

    /// Audit: toplam geri-alınan (Spurious) birim.
    #[must_use]
    pub fn spurious_units_total(&self) -> u64 {
        self.spurious_units_total
    }
    /// Audit: kapasite-eviction sayısı (SR-AUDIT-001 gözlemi).
    #[must_use]
    pub fn ledger_evicted_total(&self) -> u64 {
        self.ledger_evicted_total
    }

    fn effective_packet_thresh(&self) -> u64 {
        if self.packet_thresh_dyn == 0 {
            self.cfg.packet_threshold
        } else {
            self.packet_thresh_dyn
        }
    }
}

impl ThresholdLossDetector {
    /// DR-CS-1 (d) [READ-ONLY türetme; eşik/ledger-semantiği DEĞİŞMEZ]: MEVCUT time-threshold
    /// makinesinin bir-SONRAKİ deadline'ı — eligibility `detect_time_losses` ile BİREBİR
    /// (`have_acked` && `seq < largest_acked`); deadline = send_ns + max(srtt·num/den, floor).
    /// None = eligible-birim-yok (ör. hiç-ACK-kanıtı-yok veya tail > largest_acked —
    /// F0-tespit-(iii)-caveat'i; o-birimler mevcut-RecoverFwd/geometrik-yola-kalır).
    #[must_use]
    pub fn next_time_loss_deadline_ns(
        &self,
        srtt: Duration,
        cadence_floor: Duration,
    ) -> Option<u64> {
        if !self.have_acked {
            return None;
        }
        let floor = self.cfg.min_delay.max(cadence_floor);
        let thresh = scale_duration(srtt, self.cfg.time_num, self.cfg.time_den)
            .max(floor)
            .as_nanos() as u64;
        self.inflight
            .iter()
            .filter(|(&seq, s)| seq < self.largest_acked && self.eligible(s))
            .map(|(_, s)| s.send_ns.saturating_add(thresh))
            .min()
    }
}

impl LossDetector for ThresholdLossDetector {
    fn on_sent(&mut self, seq: u64, send_ns: u64, units: u64) {
        self.inflight.insert(
            seq,
            Sent {
                send_ns,
                units,
                evidenced: false,
            },
        );
        self.sent_units += units;
        // [TUR-2a D-1/5] pencere-paydası (bounded; eviction paydayı küçültür → ppm hafif
        // yukarı-yanlı olur, SAKLANMAZ — audit sayacıyla görünür).
        if self.sent_window.len() >= LEDGER_MAX {
            if let Some(old) = self.sent_window.pop_front() {
                self.sent_window_units = self.sent_window_units.saturating_sub(old.units);
                self.ledger_evicted_total += 1;
            }
        }
        self.sent_window.push_back(Sent {
            send_ns,
            units,
            evidenced: false,
        });
        self.sent_window_units += units;
    }

    fn on_ack(&mut self, acked: &[u64], now_ns: u64) -> Vec<u64> {
        self.on_ack_inner(acked, None, now_ns)
    }

    fn detect_time_losses(
        &mut self,
        now_ns: u64,
        srtt: Duration,
        cadence_floor: Duration,
    ) -> Vec<u64> {
        self.detect_time_losses_inner(now_ns, srtt, cadence_floor)
    }

    fn on_unrecovered(&mut self, units: u64) {
        self.unrecovered_units += units;
    }

    fn loss_pre_fec_ppm(&self) -> u64 {
        ratio_ppm(self.lost_units, self.sent_units)
    }

    fn residual_loss_ppm(&self) -> u64 {
        ratio_ppm(self.unrecovered_units, self.sent_units)
    }
}

impl ThresholdLossDetector {
    /// [ACK-BITMAP · ölçüm prototipi] Kanıt aralıklı ACK: `evidence = Some((lo, hi))` (motor seq,
    /// kapsayıcı) — aralıktaki teyitsiz uçuş kaydı negatif kanıt alır; kanıt kipi açılır ve paket /
    /// zaman eşiği bundan sonra yalnız kanıtlı seq'lere uygulanır. `lo > hi` boş aralıktır (kip yine
    /// açılır). `None` → [`LossDetector::on_ack`] ile aynı.
    pub fn on_ack_with_evidence(
        &mut self,
        acked: &[u64],
        evidence: Option<(u64, u64)>,
        now_ns: u64,
    ) -> Vec<u64> {
        self.on_ack_inner(acked, evidence, now_ns)
    }

    /// [B9a · KUYRUK KANITI] Son teyitli seq'ten (`largest_acked`) SONRA gönderilmiş ve `seq ≤ upto`
    /// olan teyitsiz kayıtları kayıp ilan eder (zamansal kanıt çağıranda:
    /// [`crate::line_guard::LineGuard::tail_lost_upto`]). Paket eşiğinin göremediği kuyruk sonu
    /// kaybıdır: arkasında teyitli iletim yoktur. Ledger'a aynı Suspected yolundan yazılır (geç ACK
    /// un-loss eder). Döner: ilan edilen seq'ler.
    pub fn declare_tail_lost(&mut self, upto: u64, now_ns: u64) -> Vec<u64> {
        if !self.have_acked || upto <= self.largest_acked {
            return Vec::new();
        }
        let from = self.largest_acked.saturating_add(1);
        let lost: Vec<u64> = self.inflight.range(from..=upto).map(|(&s, _)| s).collect();
        for seq in &lost {
            if let Some(s) = self.inflight.remove(seq) {
                self.lost_units += s.units;
                self.declare(*seq, s.units, now_ns);
            }
        }
        lost
    }

    /// [ACK-BITMAP] Kanıt kipi açık mı (salt gözlem).
    #[must_use]
    pub fn evidence_mode(&self) -> bool {
        self.evidence_mode
    }

    /// [ACK-BITMAP · KAPSAM-BOŞLUĞU] Kapsam boşluğu kuralıyla eşiğe açılan kayıt sayısı (gözlem).
    #[must_use]
    pub fn evidence_orphaned(&self) -> u64 {
        self.evidence_orphaned
    }

    /// [ACK-BITMAP] Eşik kararına uygun mu: kanıt kipi kapalıyken her kayıt (bugünkü kural).
    fn eligible(&self, s: &Sent) -> bool {
        !self.evidence_mode || s.evidenced
    }

    fn on_ack_inner(
        &mut self,
        acked: &[u64],
        evidence: Option<(u64, u64)>,
        now_ns: u64,
    ) -> Vec<u64> {
        for &seq in acked {
            self.inflight.remove(&seq);
            // [TUR-2a D-1/3] UN-LOSS: kayıp-ilan-edilmiş seq'e ACK geldi → hipotez ÇÜRÜDÜ.
            // Ledger'da Spurious'a çevrilir (Confirmed dahil — kanıt kanıttır; retransmit-sent
            // belirsizliği SENDER kolunda retx_count'la ayrışır, D-1/3 kol-2/TUR-2c).
            if let Some(ev) = self
                .events
                .iter_mut()
                .rev()
                .find(|e| e.seq == seq && e.state != LedgerState::Spurious)
            {
                ev.state = LedgerState::Spurious;
                self.spurious_units_total += ev.units;
                // [PERSIST] reorder ömrü örneği: ilan → un-loss süresi (bounded halka).
                let age = now_ns.saturating_sub(ev.declared_ns);
                self.spurious_ages[self.spurious_age_idx] = age;
                self.spurious_age_idx = (self.spurious_age_idx + 1) % SPURIOUS_AGE_RING;
                self.spurious_age_len = (self.spurious_age_len + 1).min(SPURIOUS_AGE_RING);
                self.unlossed.push(seq);
            }
            if !self.have_acked || seq > self.largest_acked {
                self.largest_acked = seq;
                self.have_acked = true;
            }
        }
        if let Some((lo, hi)) = evidence {
            // [ACK-BITMAP] Teyitliler yukarıda uçuştan çıktı; aralıkta kalan her kayıt alınmamıştı.
            self.evidence_mode = true;
            if lo <= hi {
                // [KAPSAM-BOŞLUĞU] Alıcının tabanı yalnız ilerler: `[önceki kapsam + 1, lo)`
                // aralığındaki teyitsiz kayıt hiçbir alınan ACK'te görünmedi ve bir daha
                // görünmeyecek (onu kapsayan ACK'ler dönüş yolunda kayboldu ya da aralık tel
                // tavanına kırpıldı). Bilgi kalıcı olarak yok: kayıt bugünkü (0x14) kurala döner —
                // paket ve zaman eşiğine açılır. Açılmasa teslim edilmiş birim yalnız PTO ile teyit
                // alabilir ve teyitsiz kayıtlar uçuşu doldurur (İŞ-32 / #225 tıkanması). Bedeli,
                // boşluktaki alınmış seq'lerin gereksiz yeniden iletimidir; boşluk ancak bir seq'i
                // kapsayan bütün ACK'ler kaybolunca oluşur.
                let from = self.evidence_covered_hi.map_or(0, |c| c.saturating_add(1));
                if lo > from {
                    for (_, s) in self.inflight.range_mut(from..lo) {
                        if !s.evidenced {
                            s.evidenced = true;
                            self.evidence_orphaned += 1;
                        }
                    }
                }
                for (_, s) in self.inflight.range_mut(lo..=hi) {
                    s.evidenced = true;
                }
                self.evidence_covered_hi = Some(self.evidence_covered_hi.map_or(hi, |c| c.max(hi)));
            }
        }
        if !self.have_acked {
            return Vec::new();
        }
        let la = self.largest_acked;
        let k = self.effective_packet_thresh(); // [TUR-2a] adaptif reorder-toleransı (§9.3)
                                                // Önce kayıp seq'leri topla (immutable borç), sonra kaldır.
        let lost: Vec<u64> = self
            .inflight
            .iter()
            .filter(|(&seq, s)| packet_threshold_lost(seq, la, k) && self.eligible(s))
            .map(|(&seq, _)| seq)
            .collect();
        for seq in &lost {
            if let Some(s) = self.inflight.remove(seq) {
                self.lost_units += s.units;
                self.declare(*seq, s.units, now_ns); // ledger: Suspected
            }
        }
        lost
    }

    fn detect_time_losses_inner(
        &mut self,
        now_ns: u64,
        srtt: Duration,
        cadence_floor: Duration,
    ) -> Vec<u64> {
        // [TUR-1a / D-1/1] LATER-ACK PRECONDITION (RFC 9002 §6.1'in atlanmış yarısı): time-threshold
        // KESİN kayıp sınıflandırması YALNIZ "daha yüksek seq ACK'lendi" kanıtıyla (seq < largest_acked).
        // Saf sessizlik loss metriğini ARTIRMAZ — sessizlikte tail-recovery liveness'ın işi (§5.1
        // ack_confidence → RECOVER_FWD spekülatif kopya; loss-sınıflandırması DEĞİL). Bu olmadan
        // SACK-cadence gecikmesi (K-1) temiz kanalda sistematik false-loss üretiyordu (ölçüldü: 27/27).
        // [TUR-1b / D-1/2] CADENCE-FARKINDA TABAN: kanıt olsa bile elapsed, beklenen-ACK-aralığı
        // türevi tabanı (K_c×EAI) aşmadan sınıflandırma YOK — "SACK'i henüz gelmemiş" ile "kayıp"
        // ayrımı (eşik ile elapsed aynı saat-etki-alanına çekilir, ZM-4).
        if !self.have_acked {
            return Vec::new();
        }
        let cfg = self.cfg;
        let floor = cfg.min_delay.max(cadence_floor);
        let la = self.largest_acked;
        let lost: Vec<u64> = self
            .inflight
            .iter()
            .filter(|(&seq, s)| {
                let elapsed = Duration::from_nanos(now_ns.saturating_sub(s.send_ns));
                seq < la
                    && self.eligible(s)
                    && time_threshold_lost(elapsed, srtt, floor, cfg.time_num, cfg.time_den)
            })
            .map(|(&seq, _)| seq)
            .collect();
        for seq in &lost {
            if let Some(s) = self.inflight.remove(seq) {
                self.lost_units += s.units;
                self.declare(*seq, s.units, now_ns); // ledger: Suspected [TUR-2a]
            }
        }
        lost
    }
}

// ── [E2a gösterim alt kümesi] ISEMRI-YOL3-M1 (KK-M1-02) ─────────────────────────────────────
//
// Bayraklar TEK yapıda; varsayılan = bugünkü davranış BİT-AYNI (hepsi kapalı, g = 1 ms,
// pto_probes = 1). Geçersiz değer tip kurucusunda tipli hatadır: alanlar dışarıdan doğrudan
// yazılamaz, yalnız [`E2aFlags::new`] (doğrulamalı) ve [`Default`] (geçerli) kurar. Böylece
// geçersiz değer `RuntimeConfig`'e hiç giremez ve `Sender::set_e2a_flags` hata döndürmez.

/// [E2a m1] `g` alt sınırı (ns): RFC 9002 kGranularity = 1 ms.
pub const E2A_TT_GRANULARITY_MIN_NS: u64 = 1_000_000;
/// [E2a m1] `g` üst sınırı (ns): YOL PLANI v2 §5.1 madde 1 "g ∈ [1, 200] ms [CAL]".
pub const E2A_TT_GRANULARITY_MAX_NS: u64 = 200_000_000;

/// [E2a m8 · engine §6 v1.1 KABUL KURALI (d)] Doygun `ack_delay`: V2 kodlama tavanı
/// `ACK_DELAY_UNIT_US × u16::MAX` ≈ 16.78 s (alıcının tutma süresi bilinmez). Yeni sayı değil:
/// iki mevcut sabitin çarpımı (K4G-05b madde 7'nin aynı tanımı).
pub const E2A_ACK_DELAY_SATURATED: Duration =
    Duration::from_micros(crate::ack::ACK_DELAY_UNIT_US * u16::MAX as u64);

/// [E2a gösterim] `E2aFlags::new` doğrulama hataları (tipli; panik yok).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum E2aFlagsError {
    /// `pto_probes ∉ {1, 2}`.
    #[error("pto_probes = {0}: izinli değerler 1 ve 2")]
    PtoProbesOutOfRange(u8),
    /// `tt_granularity_ns ∉ [1 ms, 200 ms]`.
    #[error("tt_granularity_ns = {0}: izinli aralık [1 ms, 200 ms]")]
    GranularityOutOfRange(u64),
    /// `gap_ack` (m5) bu sürümde uygulanmadı (KK-M1-08; Aralık) — açılamaz.
    #[error("gap_ack (m5) uygulanmadı: FeatureNotImplemented")]
    GapAckNotImplemented,
}

/// [E2a gösterim] Motor kural bayrakları (ISEMRI-YOL3-M1 KK-M1-02).
///
/// * `tt_rfc` (m1): zaman eşiği = max(9/8·max(srtt, latest_rtt), g); cadence tabanı zaman-kayıp
///   tüketicilerinden çıkar. "Daha yüksek seq ACK'lendi" ön şartı korunur.
/// * `tt_granularity_ns` (m1): `g`, [1 ms, 200 ms].
/// * `rtt_rule_v11` (m8): engine §6 v1.1 KABUL KURALI (05b RTT örnek kuralı).
/// * `iw_idle_hold` (m6): Idle'da (ölçümsüz) kova ilk pencerede tutulur.
/// * `pto_probes` (PTO 2): PTO turu başına prob sayısı, {1, 2}.
/// * `gap_ack` (m5): boşlukta anında ACK — bu sürümde UYGULANMADI, `true` tipli hatadır.
///
/// Varsayılan: hepsi kapalı, `g` = 1 ms, `pto_probes` = 1 → bugünkü davranış bit-aynı.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct E2aFlags {
    tt_rfc: bool,
    tt_granularity_ns: u64,
    rtt_rule_v11: bool,
    iw_idle_hold: bool,
    pto_probes: u8,
    gap_ack: bool,
}

impl Default for E2aFlags {
    fn default() -> Self {
        Self {
            tt_rfc: false,
            tt_granularity_ns: E2A_TT_GRANULARITY_MIN_NS,
            rtt_rule_v11: false,
            iw_idle_hold: false,
            pto_probes: 1,
            gap_ack: false,
        }
    }
}

impl E2aFlags {
    /// Doğrulamalı kurucu; argüman sırası KK-M1-02 alan sırasıdır.
    ///
    /// # Errors
    /// [`E2aFlagsError`] — `pto_probes ∉ {1, 2}`, `tt_granularity_ns ∉ [1 ms, 200 ms]` ya da
    /// `gap_ack = true` (m5 uygulanmadı).
    pub fn new(
        tt_rfc: bool,
        tt_granularity_ns: u64,
        rtt_rule_v11: bool,
        iw_idle_hold: bool,
        pto_probes: u8,
        gap_ack: bool,
    ) -> Result<Self, E2aFlagsError> {
        if !(1..=2).contains(&pto_probes) {
            return Err(E2aFlagsError::PtoProbesOutOfRange(pto_probes));
        }
        if !(E2A_TT_GRANULARITY_MIN_NS..=E2A_TT_GRANULARITY_MAX_NS).contains(&tt_granularity_ns) {
            return Err(E2aFlagsError::GranularityOutOfRange(tt_granularity_ns));
        }
        if gap_ack {
            return Err(E2aFlagsError::GapAckNotImplemented);
        }
        Ok(Self {
            tt_rfc,
            tt_granularity_ns,
            rtt_rule_v11,
            iw_idle_hold,
            pto_probes,
            gap_ack,
        })
    }

    /// m1 bayrağı.
    #[must_use]
    pub fn tt_rfc(self) -> bool {
        self.tt_rfc
    }
    /// m1 `g` (ns).
    #[must_use]
    pub fn tt_granularity_ns(self) -> u64 {
        self.tt_granularity_ns
    }
    /// m1 `g` (süre).
    #[must_use]
    pub fn tt_granularity(self) -> Duration {
        Duration::from_nanos(self.tt_granularity_ns)
    }
    /// m8 bayrağı.
    #[must_use]
    pub fn rtt_rule_v11(self) -> bool {
        self.rtt_rule_v11
    }
    /// m6 bayrağı.
    #[must_use]
    pub fn iw_idle_hold(self) -> bool {
        self.iw_idle_hold
    }
    /// PTO turu başına prob sayısı ({1, 2}).
    #[must_use]
    pub fn pto_probes(self) -> u8 {
        self.pto_probes
    }
    /// m5 bayrağı (bu sürümde daima `false`).
    #[must_use]
    pub fn gap_ack(self) -> bool {
        self.gap_ack
    }
}

/// [E2a gözlem] Sender'ın E2a kollarının SALT GÖZLEM sayaçları (INV-007: karar girdisi değil).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct E2aDiag {
    /// m8 KABUL KURALI (d)/(e) ile reddedilen RTT örneği sayısı (yalnız `rtt_rule_v11` açıkken artar).
    pub rtt_rule_refused: u64,
    /// Estimator'a ACK yolundan kabul edilen son RTT örneğinin anı (ns); tazelik bunun yaşından
    /// okunur (engine §6 v1.1 TAZELİK yalnız gözlem; eşikli `rtt_stale` sayacı Aralık).
    pub rtt_last_accept_ns: Option<u64>,
    /// PTO 2: ikinci prob wire emisyonu sayısı.
    pub pto2_emitted: u64,
    /// PTO 2: tur değiştiği ya da hedef artık teyitsiz olmadığı için boşaltılan ikinci prob yuvası.
    pub pto2_cleared: u64,
}

#[cfg(test)]
mod evidence_tests {
    //! [ACK-BITMAP · ölçüm prototipi] Kanıt aralığı: aralık dışı seq bilinmiyor (eşik kararı yok),
    //! aralık içi gerçek kayıp ilan edilir; kanıtsız yol bugünkü kural.
    use super::*;

    const MS: u64 = 1_000_000;

    fn sent(d: &mut ThresholdLossDetector, n: u64) {
        for s in 0..n {
            d.on_sent(s, s * MS, 1);
        }
    }

    #[test]
    fn packet_threshold_only_inside_the_evidence_span() {
        let mut d = ThresholdLossDetector::new();
        sent(&mut d, 20);
        // İlk ACK kanıt aralığı [0, 9]: 3 alınmadı; 10..19 henüz bildirilmedi.
        let acked: Vec<u64> = (0..10).filter(|s| *s != 3).collect();
        let lost = d.on_ack_with_evidence(&acked, Some((0, 9)), 100 * MS);
        assert_eq!(lost, vec![3], "yalnız aralık içi gerçek kayıp");
        assert!(d.evidence_mode());
        // Sonraki ACK [8, 19] (iki ACK'te görünme kuralı: önceki aralıkla örtüşür): 12, 15
        // alınmadı. Boşluk yok → kapsam boşluğu kuralı hiçbir şey açmaz.
        let acked2: Vec<u64> = (10..20).filter(|s| *s != 12 && *s != 15).collect();
        let lost2 = d.on_ack_with_evidence(&acked2, Some((8, 19)), 200 * MS);
        assert_eq!(lost2, vec![12, 15]);
        assert_eq!(d.evidence_orphaned(), 0);
    }

    /// [KAPSAM-BOŞLUĞU] Kanıt aralığı önceki kapsamın üstünden başlarsa (aradaki seq'leri kapsayan
    /// ACK'ler dönüş yolunda kayboldu) aradaki teyitsiz kayıtlar eşiğe açılır: bilgi bir daha
    /// gelmeyecek, kayıt bugünkü (0x14) kurala döner. Aralığın ÜSTÜ (henüz bildirilmemiş) açılmaz.
    #[test]
    fn coverage_gap_reverts_unseen_records_to_the_threshold_rule() {
        let mut d = ThresholdLossDetector::new();
        sent(&mut d, 30);
        let lost = d.on_ack_with_evidence(&(0..5).collect::<Vec<_>>(), Some((0, 4)), 100 * MS);
        assert!(lost.is_empty());
        // [5, 9]'u kapsayan ACK'ler kayboldu; gelen ACK [10, 19]'u bildiriyor (hepsi alındı).
        let lost = d.on_ack_with_evidence(&(10..20).collect::<Vec<_>>(), Some((10, 19)), 200 * MS);
        assert_eq!(
            lost,
            vec![5, 6, 7, 8, 9],
            "boşluktaki kayıtlar paket eşiğine açıldı"
        );
        assert_eq!(d.evidence_orphaned(), 5);
        // 20..29 aralığın üstünde: bilinmiyor, ilan yok.
        let t = d.detect_time_losses(10_000 * MS, Duration::from_millis(10), Duration::ZERO);
        assert!(t.is_empty(), "bildirilmemiş seq ilan edildi: {t:?}");
        // İlk kanıtlı ACK'in tabanı 0'ın üstündeyse (ilk ACK'ler kayboldu) aynı kural.
        let mut e = ThresholdLossDetector::new();
        sent(&mut e, 10);
        let lost = e.on_ack_with_evidence(&(6..10).collect::<Vec<_>>(), Some((6, 9)), 50 * MS);
        assert_eq!(lost, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(e.evidence_orphaned(), 6);
    }

    #[test]
    fn time_threshold_applies_to_evidenced_seq_below_reorder_threshold() {
        let mut d = ThresholdLossDetector::new();
        sent(&mut d, 10);
        // 8 alınmadı ama largest − 8 = 1 < k: paket eşiği bekler; kanıtlı → zaman eşiği ilan eder.
        let acked: Vec<u64> = (0..10).filter(|s| *s != 8).collect();
        assert!(d
            .on_ack_with_evidence(&acked, Some((0, 9)), 20 * MS)
            .is_empty());
        let t = d.detect_time_losses(1_000 * MS, Duration::from_millis(10), Duration::ZERO);
        assert_eq!(t, vec![8]);
    }

    #[test]
    fn without_evidence_the_rule_is_unchanged() {
        let mut a = ThresholdLossDetector::new();
        let mut b = ThresholdLossDetector::new();
        sent(&mut a, 20);
        sent(&mut b, 20);
        let acked: Vec<u64> = (10..20).filter(|s| *s != 12).collect();
        let la = a.on_ack(&acked, 100 * MS);
        let lb = b.on_ack_with_evidence(&acked, None, 100 * MS);
        assert_eq!(la, lb);
        assert_eq!(
            la,
            (0..10).chain([12]).collect::<Vec<_>>(),
            "bugünkü kural: 0..9 da"
        );
        assert!(!b.evidence_mode());
    }

    #[test]
    fn empty_span_turns_evidence_mode_on_without_marking() {
        let mut d = ThresholdLossDetector::new();
        sent(&mut d, 10);
        let lost = d.on_ack_with_evidence(&[9], Some((1, 0)), 10 * MS);
        assert!(lost.is_empty());
        assert!(d.evidence_mode());
    }
}
