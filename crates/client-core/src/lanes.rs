//! [YOL3-T1] İnce şeritler — S1 `send(.., class)`'in sunum katmanı (gösterim; EK-1 D-09,
//! sahip kararı v4 III.2; tasarım notu `docs/design/T1-SERITLER.md`).
//!
//! Gösterim; kapılı PoC ölçümü Aralık; ARQ yolu, FEC Aralık'ta.
//!
//! # Ne yapar
//!
//! Oturum başına dört sunum kanalı ([`Lane`]): PTT · SIG · TEXT · FILE. Sınıf → şerit eşlemesi
//! YALNIZ S1 parametresinden okunur ([`Lane::of`]); birim baytı ve kayıt türü OKUNMAZ (v4 K3;
//! INV-ENGINE-SOC, EK-1 D-04 notu). Şerit içi FIFO'dur. Pompa ([`SessionLanes::pop_next`])
//! şeritleri kabul sırasıyla (PTT > SIG > TEXT > FILE) boşaltır; FILE şeridi ayrıca pencerelidir:
//! uca verilmiş ve teyidi gelmemiş en çok `W` dosya birimi ([`LaneConfig::file_window_units`],
//! varsayılan [`DEFAULT_FILE_WINDOW_UNITS`]). Teyit, veri yolunun birim başına ilk-ACK olayıdır
//! (`ClientHandle::try_acked`); kimlik veri yolunun sıralı birim kimliğidir.
//!
//! Motora (`adaptive-transport`) hiçbir şey eklenmez; tel, altın vektör ve ürün profili
//! değişmez. Kayıp gönderim hızını DÜŞÜRMEZ (INV-RATE-1 motor kuralıdır; burada hız yoktur):
//! pencere yalnız teyitsiz dosya birimi SAYISINI sınırlar.
//!
//! # Sınırlar (SR-AUDIT-001)
//!
//! Her şerit tavanlıdır ([`LaneConfig::caps`]); tavan doluyken yeni birim reddedilir
//! ([`LaneFull`] → S1 `Backpressure`), tahsis tavan denetiminden SONRA yapılır. Uçuştaki dosya
//! kimlikleri kümesi `W` ile sınırlıdır.
//!
//! # Şerit başına kabul genişliği
//!
//! [`LaneConfig::admit_widths`] (varsayılan PTT/SIG/TEXT 256, FILE 4096) iki uçta aynıdır. Alıcı
//! bir şeridin birimini yalnız o şeridin penceresi içindeyse kabul eder; gönderici her şeritte
//! sıradaki birimi şeridin teyit sınırından en çok `genişlik − 1` ileride verir
//! ([`SessionLanes::set_span_rooms`]). Sınıra dayanan şerit burada bekler, pompa öbür şeritlere
//! geçer: bir şeridin eksik sıra başı başka şeridin gönderimini durdurmaz.
//!
//! # Motor birikimi (yalnız yön hızları dosya penceresini büyüttüğünde)
//!
//! Motorun gönderim kuyruğu FIFO boşalır ve şerit sırasını bilmez; şerit sırası yalnız burada
//! bekleyen birime uygulanır. Yön hızları dosya penceresini profil penceresine büyüttüğünde
//! ([`file_window_floor`]) pompa dosya birimini motora ancak motorun gönderilmemiş birikimi
//! [`file_backlog_bound_units`]'ın altındayken verir; pencereye alınan fazlası burada bekler
//! ([`SessionLanes::set_file_backlog_room`]). PTT, SIG ve TEXT bu sınırdan etkilenmez, motora
//! hemen gider. Yön hızı yokken sınır yoktur (bugünkü yol).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Instant;

use kama_contracts::handles::SessionHandle;
use kama_contracts::s1::{CompressionPolicy, DeliveryPolicy, TrafficClass};

/// Gösterim varsayılanı W (v4 K6): teyitsiz dosya birimi sayısı. Türetme ve alt sınır:
/// [`file_window_covers_bdp`] (KK-T1-09).
pub const DEFAULT_FILE_WINDOW_UNITS: u32 = 5;

/// [ŞERİT-W] Yol-tabanlı dosya penceresinin BDP kazancı: pencere ≈ `2 × BtlBw × RTprop`. 2 = BBR'ın
/// kendi uçuş hedefi (cwnd_gain): daha küçük pencere dosyayı uygulama-sınırlı bırakır (motor
/// BtlBw'yi büyütemez), daha büyüğü yalnız metnin/PTT'nin önündeki motor kuyruğunu uzatır.
pub const FILE_WINDOW_BDP_GAIN: u64 = 2;

/// [ŞERİT-W] Yol-tabanlı dosya penceresinin üst sınırı (birim; SR-AUDIT-001 — uçuştaki dosya
/// kimlikleri kümesi sınırlı kalır).
pub const MAX_FILE_WINDOW_UNITS: u32 = 1024;

/// [ŞERİT-KUYRUK] Motorun gönderilmemiş birikiminin alt sınırı (birim): dosya birimi motora
/// yalnız birikim bunun altındayken verilir ([`file_backlog_bound_units`]).
///
/// Neden 2: motor yeni birimi pacer'ın o birime yetecek kredisi olduğunda tele verir; bu
/// hızlarda pacing adımı tek datagramdır (12,5 kB/s'de 1 013 B'lik birim ≈ 80 ms, motorun pacing
/// tiki 1 ms). Biri tele çıkarken biri sırada beklerse motor şerit katmanını hiç beklemez: şerit
/// katmanı her S1 çağrısında (`drive`) yeniden doldurur. Daha büyük birikim yalnız sonradan gelen
/// metnin/PTT'nin önündeki dosya verisini uzatır (motor kuyruğu FIFO'dur, şerit sırasını bilmez).
pub const FILE_BACKLOG_MIN_UNITS: u64 = 2;

/// [ŞERİT-KUYRUK] Motor kuyruğunda tutulan dosya verisinin süre ufku (ns): birikim sınırı en az
/// yukarı yön hızında bu kadar veridir ([`file_backlog_bound_units`]). 40 ms = ürün düğümünün iki
/// turu (trafiksiz turu 20 ms; `kama-node` `NODE_TICK`, veri alıcısının ACK zamanlayıcısıyla aynı
/// mertebe). Hızlı yukarı yönde iki birim iki S1 çağrısı arasında biter; ufuk motorun iki tur
/// boyunca boş kalmamasını sağlar. Metnin motor kuyruğunda bekleyebileceği süre böylece
/// `max(2 birim / hız, 40 ms)` ile sınırlıdır — bant genişliğinden bağımsız.
pub const FILE_BACKLOG_HORIZON_NS: u64 = 40_000_000;

/// [ŞERİT-GENİŞLİK] PTT, SIG ve TEXT şeritlerinin varsayılan kabul genişliği (birim).
pub const DEFAULT_RT_ADMIT_WIDTH: u64 = 256;
/// [ŞERİT-GENİŞLİK] FILE şeridinin varsayılan kabul genişliği (birim; ürünün
/// `RuntimeConfig::max_inflight_units` değeriyle aynı).
pub const DEFAULT_FILE_ADMIT_WIDTH: u64 = 4096;
/// [ŞERİT-GENİŞLİK] Varsayılan kabul genişlikleri, [`Lane::ALL`] sırasıyla.
pub const DEFAULT_ADMIT_WIDTHS: [u64; 4] = [
    DEFAULT_RT_ADMIT_WIDTH,
    DEFAULT_RT_ADMIT_WIDTH,
    DEFAULT_RT_ADMIT_WIDTH,
    DEFAULT_FILE_ADMIT_WIDTH,
];

/// PTT şeridinin varsayılan tavanı (birim) — `[KALİBRASYON]`, normatif DEĞİL.
pub const DEFAULT_PTT_CAP: usize = 64;
/// SIG şeridinin varsayılan tavanı (birim) — `[KALİBRASYON]`.
pub const DEFAULT_SIG_CAP: usize = 64;
/// TEXT şeridinin varsayılan tavanı (birim) — `[KALİBRASYON]`; kama-app TEXT outbox tavanı
/// (`MAX_OUTBOX_UNACKED` = 256) ile aynı mertebe.
pub const DEFAULT_TEXT_CAP: usize = 256;

/// Gösterim profili (v4 III.1): 12,5 kB/s darboğaz.
pub const GOSTER_BOTTLENECK_BYTES_PER_S: u64 = 12_500;
/// Gösterim profili (v4 III.1): RTT 300 ms.
pub const GOSTER_RTT_MS: u64 = 300;

/// Sunum kanalı. Bildirim sırası KABUL sırasıdır (PTT > SIG > TEXT > FILE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lane {
    /// `Vo`, `VoRel` (PTT; D-10 B: Reliable-sıralı).
    Ptt,
    /// `Sig`.
    Sig,
    /// `Be`, `Ctrl` (TEXT, alındılar).
    Text,
    /// `Bk` (dosya); pencereli.
    File,
}

impl Lane {
    /// Kabul sırası.
    pub const ALL: [Self; 4] = [Self::Ptt, Self::Sig, Self::Text, Self::File];

    /// KK-T1-04: sınıf → şerit. Tek eşleme noktası.
    #[must_use]
    pub const fn of(class: TrafficClass) -> Self {
        match class {
            TrafficClass::Vo | TrafficClass::VoRel => Self::Ptt,
            TrafficClass::Sig => Self::Sig,
            TrafficClass::Be | TrafficClass::Ctrl => Self::Text,
            TrafficClass::Bk => Self::File,
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Ptt => 0,
            Self::Sig => 1,
            Self::Text => 2,
            Self::File => 3,
        }
    }
}

/// Şerit yapılandırması (KK-T1-05). `ClientTransportConfig::lanes = None` şeritleri kapatır
/// (bugünkü yol).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaneConfig {
    /// W: FILE şeridinin uca verdiği ve teyidi gelmemiş en çok birim sayısı (runtime parametresi).
    pub file_window_units: u32,
    /// Şerit tavanları (birim), [`Lane::ALL`] sırasıyla: PTT, SIG, TEXT, FILE.
    pub caps: [usize; 4],
    /// [ŞERİT-GENİŞLİK] Şerit başına kabul genişliği (birim), [`Lane::ALL`] sırasıyla. İKİ UÇ AYNI
    /// değeri kullanır (öbür şerit ayarları gibi):
    ///
    /// * alıcı bir şeridin birimini yalnız o şeridin sıra başından bu kadar birim içindeyse kabul
    ///   eder (`runtime::ExpectedSessions::set_lane_admit_windows`); sıralayıcı şerit başına en
    ///   çok bu kadar birim tutar;
    /// * gönderici bir şeritte sıradaki birimi, şeridin teyit sınırından en çok `genişlik − 1`
    ///   ileride verir ([`SessionLanes::set_span_rooms`]). Sınıra dayanan şerit bekler, öbür
    ///   şeritler vermeyi sürdürür.
    ///
    /// Varsayılan [`DEFAULT_ADMIT_WIDTHS`]: PTT/SIG/TEXT 256, FILE 4096. Tek oturumluk alıcı tampon
    /// sınırı bunlardan türer (`transport::receiver_buffer_bound_units`).
    pub admit_widths: [u64; 4],
}

impl LaneConfig {
    /// W'li yapılandırma; tavanlar varsayılan, FILE tavanı `2·W`.
    #[must_use]
    pub fn with_file_window(file_window_units: u32) -> Self {
        let file_cap = usize::try_from(file_window_units)
            .unwrap_or(usize::MAX)
            .saturating_mul(2);
        Self {
            file_window_units,
            caps: [DEFAULT_PTT_CAP, DEFAULT_SIG_CAP, DEFAULT_TEXT_CAP, file_cap],
            admit_widths: DEFAULT_ADMIT_WIDTHS,
        }
    }

    /// Tipli doğrulama: W ≥ 1, her tavan ≥ 1, her kabul genişliği ≥ 1, tavanlar toplamı ≤ veri
    /// yolunun teklif kuyruğu (`RuntimeConfig::offer_queue`).
    ///
    /// # Errors
    /// [`LaneConfigError`].
    pub fn validate(&self, offer_queue: usize) -> Result<(), LaneConfigError> {
        if self.file_window_units == 0 {
            return Err(LaneConfigError::ZeroWindow);
        }
        for lane in Lane::ALL {
            if self.caps[lane.index()] == 0 {
                return Err(LaneConfigError::ZeroCap { lane });
            }
            if self.admit_widths[lane.index()] == 0 {
                return Err(LaneConfigError::ZeroAdmitWidth { lane });
            }
        }
        let total = self
            .caps
            .iter()
            .fold(0usize, |acc, &c| acc.saturating_add(c));
        if total > offer_queue {
            return Err(LaneConfigError::CapsExceedOfferQueue { total, offer_queue });
        }
        Ok(())
    }
}

impl Default for LaneConfig {
    /// Gösterim varsayılanı: W = 5; tavanlar PTT 64 · SIG 64 · TEXT 256 · FILE 10.
    fn default() -> Self {
        Self::with_file_window(DEFAULT_FILE_WINDOW_UNITS)
    }
}

/// Geçersiz şerit yapılandırması.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LaneConfigError {
    /// W = 0: FILE şeridi hiç birim veremezdi.
    #[error("şerit: dosya penceresi W = 0")]
    ZeroWindow,
    /// Bir şeridin tavanı 0.
    #[error("şerit: {lane:?} tavanı 0")]
    ZeroCap {
        /// Tavanı 0 olan şerit.
        lane: Lane,
    },
    /// Bir şeridin kabul genişliği 0 (şerit hiç birim veremezdi).
    #[error("şerit: {lane:?} kabul genişliği 0")]
    ZeroAdmitWidth {
        /// Genişliği 0 olan şerit.
        lane: Lane,
    },
    /// Tavanlar toplamı veri yolunun teklif kuyruğunu aşıyor.
    #[error("şerit: tavanlar toplamı {total} > teklif kuyruğu {offer_queue}")]
    CapsExceedOfferQueue {
        /// Tavanlar toplamı.
        total: usize,
        /// `RuntimeConfig::offer_queue`.
        offer_queue: usize,
    },
}

/// [ŞERİT-W] Yolun ölçülen BDP'sine göre dosya penceresi (birim):
/// `clamp(⌈FILE_WINDOW_BDP_GAIN · btlbw · rtprop / unit_bytes⌉, min_units, MAX_FILE_WINDOW_UNITS)`.
/// Ölçüm yoksa (`btlbw == 0` ya da `rtprop_ns == 0`) ya da `unit_bytes == 0` → `min_units`.
///
/// Neden: sabit W (gösterim varsayılanı 5) dosya hızını `W · S / RTT`'de tavanlar (5 × 1013 B /
/// 0,3 s ≈ 17 kB/s); bunun üstündeki her bağlantıda dosya aktarımı bağlantıyı dolduramaz. Pencere
/// BDP ile büyüyünce metnin/PTT'nin önündeki dosya verisi en çok `FILE_WINDOW_BDP_GAIN` BDP'dir
/// (≈ 2·RTprop ek bekleme) — sınırlı ve bant genişliğinden bağımsız.
#[must_use]
pub fn file_window_for_path(
    min_units: u32,
    unit_bytes: u64,
    btlbw_bps: u64,
    rtprop_ns: u64,
) -> u32 {
    let floor = min_units.clamp(1, MAX_FILE_WINDOW_UNITS);
    if btlbw_bps == 0 || rtprop_ns == 0 || unit_bytes == 0 {
        return floor;
    }
    let bdp_bytes = u128::from(btlbw_bps) * u128::from(rtprop_ns) / 1_000_000_000;
    let want = (u128::from(FILE_WINDOW_BDP_GAIN) * bdp_bytes).div_ceil(u128::from(unit_bytes));
    let want = u32::try_from(want).unwrap_or(u32::MAX);
    want.clamp(floor, MAX_FILE_WINDOW_UNITS)
}

/// [ASİMETRİK-YOL] Dosya penceresinin tabanı (birim; [`file_window_for_path`]'in `min_units`'i):
/// yapılandırma tabanı ya da yön hızlarının port göndericisine verdiği ilk pencereyi
/// (`runtime::link_profile_window_bytes`) dolduracak birim sayısı, büyüğü; tavanı
/// [`MAX_FILE_WINDOW_UNITS`]. `profile_window_bytes == None` ya da `unit_bytes == 0` →
/// `configured` (bugünkü yol).
///
/// Neden: BDP penceresi (`BtlBw × RTprop`) teyidin her RTprop'ta geldiğini varsayar. Yön hızları
/// verildiğinde alıcı ACK'leri dar dönüş yönünün bütçesine göre aralıklar (62 B/s dönüşte
/// ≈ 5,4 s'de bir); teyitsiz dosya birimi bir aralık boyunca pencerede kalır. Pencere 5 birimde
/// kalırsa dosya `5 · birim / aralık` hızına iner (12,5 kB/s ileri, 62 B/s dönüş hücresinde
/// ≈ 0,8 kB/s; ölçüm: 40 × 900 B şeritlerle 51,6 s, şeritsiz 13,4 s). Gönderici o aralığı zaten
/// ilk penceresine katmıştır; şerit penceresi aynı pencereyi doldurabilmelidir.
#[must_use]
pub fn file_window_floor(
    configured: u32,
    unit_bytes: u64,
    profile_window_bytes: Option<u64>,
) -> u32 {
    let Some(window) = profile_window_bytes else {
        return configured;
    };
    if unit_bytes == 0 {
        return configured;
    }
    let units = u32::try_from(window.div_ceil(unit_bytes))
        .unwrap_or(u32::MAX)
        .min(MAX_FILE_WINDOW_UNITS);
    configured.max(units)
}

/// [ŞERİT-KUYRUK] Motorun gönderilmemiş birikim sınırı (birim): `max(FILE_BACKLOG_MIN_UNITS,
/// ⌈uplink_bps · FILE_BACKLOG_HORIZON_NS / unit_bytes⌉)`, tavanı [`MAX_FILE_WINDOW_UNITS`].
/// `unit_bytes == 0` → [`FILE_BACKLOG_MIN_UNITS`].
///
/// Neden: yön hızları dosya penceresini profil penceresine büyüttüğünde ([`file_window_floor`],
/// 12,5 kB/s ileri, 62 B/s dönüşte 67 birim) şerit katmanı bütün pencereyi bir anda motora
/// veriyordu. Motorun gönderim kuyruğu FIFO boşalır ve şerit sırasını bilmez: dosyanın başında
/// sunulan metin ≈ 40 dosya biriminin arkasına girdi (S1 hücresi, 40 × 900 B: 3,19 / 0,31 /
/// 2,48 s). Şerit sırası (PTT > SIG > TEXT > FILE) yalnız şerit katmanında bekleyen birime
/// uygulanır; motora verilmiş birim sırayı geçemez. Sınır motorun kuyruğunu pacer'ı besleyecek
/// kadar tutar, gerisini dosya penceresinde (kabul edilmiş, motora verilmemiş) bekletir; pencere
/// boyu değişmez.
#[must_use]
pub fn file_backlog_bound_units(unit_bytes: u64, uplink_bps: u64) -> u64 {
    if unit_bytes == 0 {
        return FILE_BACKLOG_MIN_UNITS;
    }
    let horizon_bytes =
        u128::from(uplink_bps) * u128::from(FILE_BACKLOG_HORIZON_NS) / 1_000_000_000;
    let units = u64::try_from(horizon_bytes.div_ceil(u128::from(unit_bytes))).unwrap_or(u64::MAX);
    units
        .max(FILE_BACKLOG_MIN_UNITS)
        .min(u64::from(MAX_FILE_WINDOW_UNITS))
}

/// KK-T1-09: `W` dosya birimi (her biri en çok `unit_bytes`) motor kuyruğunda en az bir BDP
/// (`bottleneck_bytes_per_s × rtt_ms / 1000`) tutar mı.
#[must_use]
pub const fn file_window_covers_bdp(
    file_window_units: u32,
    unit_bytes: u64,
    bottleneck_bytes_per_s: u64,
    rtt_ms: u64,
) -> bool {
    let window = (file_window_units as u64).saturating_mul(unit_bytes);
    let bdp = bottleneck_bytes_per_s.saturating_mul(rtt_ms) / 1000;
    window >= bdp
}

/// Şerit tavanı dolu (S1 `Backpressure`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaneFull;

/// Şeritte bekleyen birim: S1 `send`'in argümanları, aynen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedUnit {
    /// Birim baytları (opak; okunmaz).
    pub bytes: Vec<u8>,
    /// `PreparedUnit::compression_policy`, aynen.
    pub compression_policy: CompressionPolicy,
    /// Teslim politikası, aynen.
    pub policy: DeliveryPolicy,
    /// Sınıf, aynen (uca verilirken S1'e geri verilir).
    pub class: TrafficClass,
}

/// Şerit sayaçları — salt gözlem; karar okumaz.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LaneStats {
    /// Şeritlere kabul edilen birimler, [`Lane::ALL`] sırasıyla.
    pub accepted: [u64; 4],
    /// Şeritten uca verilen birimler, [`Lane::ALL`] sırasıyla.
    pub given: [u64; 4],
    /// Şerit tavanı dolu olduğu için reddedilen birimler (`Backpressure`), [`Lane::ALL`] sırasıyla.
    pub refused: [u64; 4],
    /// Şeritte beklerken süresi dolan `DeadlineBounded` birimler (uca verilmedi).
    pub lane_expired: u64,
    /// Oturumu etkin olmaktan çıktığı (supersede/kapanış) için şeritte düşen birimler — S1 K7:
    /// teslim edilmemiş birimler yeni oturuma TAŞINMAZ.
    pub lane_dropped: u64,
    /// Uç, şeritten verilen birimi `Backpressure` dışı bir hatayla reddetti (savunma; beklenmez).
    pub give_failed: u64,
    /// FILE penceresinden teyitle düşen birimler.
    pub file_acked: u64,
    /// [ŞERİT-AÇIKLIK] Pompa turunda şeridin, sıradaki birimi alıcının kabul penceresinin dışına
    /// düşeceği için atlandığı tur sayısı ([`SessionLanes::set_span_rooms`]), [`Lane::ALL`]
    /// sırasıyla.
    pub span_blocked: [u64; 4],
    /// Teyit kanalından okunan bütün olaylar (her sınıf).
    pub acks_drained: u64,
    /// [ŞERİT-KUYRUK] Pompa turunda dosya penceresine alınmış birimin, motorun gönderilmemiş
    /// birikimi sınırda olduğu için motora verilmediği tur sayısı
    /// ([`SessionLanes::set_file_backlog_room`]).
    pub file_backlog_held: u64,
    /// [S1b · ŞERİT-W] Pompa turunda bekleyen dosya birimi FILE penceresi dolu olduğu için uca
    /// verilmedi (pencereye alınamadı): tur sayısı.
    pub file_window_full_held: u64,
    /// [S1b] Pencere dolu ve birikim sınırı epizotları: tutma kalktığı (tutan → tutmayan pompa
    /// turu) kenar sayısı. Pompa sıklığına ölçeklenmez.
    pub file_window_full_episodes: u64,
    pub file_backlog_episodes: u64,
    /// [S1b] Pencere dolu ve birikim sınırı süresi (ns): tutan bir pompa turundan sonraki pompa
    /// turuna dek geçen süre (iki pompa arası, `Instant`).
    pub file_window_full_ns: u64,
    pub file_backlog_ns: u64,
}

/// Bir oturumun şeritleri.
#[derive(Debug)]
pub struct SessionLanes {
    queues: [VecDeque<QueuedUnit>; 4],
    caps: [usize; 4],
    window: usize,
    /// FILE şeridinin uca verdiği, teyidi gelmemiş birim kimlikleri (≤ W).
    file_inflight: BTreeSet<u64>,
    /// [ŞERİT-KUYRUK] Dosya penceresine alınmış (W'ye sayılır) ama motorun gönderilmemiş birikimi
    /// sınırda olduğu için uca henüz verilmemiş birimler, şerit sırasıyla. Yalnız birikim sınırı
    /// etkinken dolar; `file_inflight` ile toplamı ≤ W.
    file_staged: VecDeque<QueuedUnit>,
    /// [ŞERİT-KUYRUK] Motorun birikim sınırına dek daha kaç birim verilebilir
    /// ([`Self::set_file_backlog_room`]); `None` = sınır yok (bugünkü yol).
    backlog_room: Option<u64>,
    /// Son pompa turunda dosya birimi birikim sınırı yüzünden bekletildi mi (sayaç için).
    backlog_hit: bool,
    /// [ŞERİT-AÇIKLIK] Alıcının kabul penceresi dolmadan şerit başına daha kaç birim verilebilir
    /// ([`Self::set_span_rooms`]); `u64::MAX` = sınır yok.
    span_room: [u64; 4],
    /// Son pompa turunda şerit açıklık yüzünden atlandı mı (sayaç için).
    span_hit: [bool; 4],
    /// [S1b] Son `pop_next` çağrısında bekleyen dosya birimi pencere dolu olduğu için verilmedi mi.
    window_hit: bool,
    /// [S1b] Son `pop_next` çağrısının anı ve önceki pompa turunun (an, pencere dolu, birikim
    /// sınırı) gözlemi; yalnız sayaç içindir, karar okumaz.
    diag_last_now: Option<Instant>,
    diag_prev_pump: Option<(Instant, bool, bool)>,
}

impl SessionLanes {
    /// Boş şeritler.
    #[must_use]
    pub fn new(cfg: &LaneConfig) -> Self {
        Self {
            queues: Default::default(),
            caps: cfg.caps,
            window: usize::try_from(cfg.file_window_units).unwrap_or(usize::MAX),
            file_inflight: BTreeSet::new(),
            file_staged: VecDeque::new(),
            backlog_room: None,
            backlog_hit: false,
            span_room: [u64::MAX; 4],
            span_hit: [false; 4],
            window_hit: false,
            diag_last_now: None,
            diag_prev_pump: None,
        }
    }

    /// Birimi sınıfının şeridine koyar (şerit içi FIFO). Tavan denetimi eklemeden ÖNCE.
    ///
    /// # Errors
    /// [`LaneFull`] — şerit tavanda; birim alınmadı.
    pub fn push(&mut self, unit: QueuedUnit) -> Result<Lane, LaneFull> {
        let lane = Lane::of(unit.class);
        let q = &mut self.queues[lane.index()];
        if q.len() >= self.caps[lane.index()] {
            return Err(LaneFull);
        }
        q.push_back(unit);
        Ok(lane)
    }

    /// Uç geri bastı: birim şeridinin BAŞINA döner (sıra korunur). Tavan denetimi yoktur: birim
    /// az önce bu şeritten çıktı. Birikim sınırı etkinken dosya birimi bekletme kuyruğundan
    /// çıkmıştır; oraya, başa döner (pencerede ve açıklıkta sayılı kalır).
    pub fn push_front(&mut self, lane: Lane, unit: QueuedUnit) {
        if lane == Lane::File && self.backlog_room.is_some() {
            self.file_staged.push_front(unit);
            return;
        }
        self.queues[lane.index()].push_front(unit);
    }

    /// Kabul sırasıyla uca verilecek sıradaki birim. FILE şeridi pencere doluysa atlanır; açıklık
    /// sınırına dayanan HER şerit atlanır ve sıradaki uygun şeride geçilir (bir şeridin sınırı
    /// öbürlerini durdurmaz). Süresi dolmuş `DeadlineBounded` birim çıkarılır ve `expired`'da
    /// sayılır (uca verilmez).
    ///
    /// [ŞERİT-KUYRUK] Birikim sınırı etkinken FILE şeridi iki adımdır: (1) pencere ve açıklık
    /// izin verdikçe birim şerit kuyruğundan dosya penceresine alınır (bekletme kuyruğu; açıklık
    /// burada düşer), (2) motorun birikimine yer varsa bekletme kuyruğunun başı uca verilir. PTT,
    /// SIG ve TEXT bu sınırdan etkilenmez.
    pub fn pop_next(&mut self, now: Instant, expired: &mut u64) -> Option<(Lane, QueuedUnit)> {
        self.diag_last_now = Some(now);
        for lane in Lane::ALL {
            if lane == Lane::File {
                // [S1b] Pencere dolu gözlemi bu çağrıda yeniden kurulur (salt sayaç).
                self.window_hit = false;
                if let Some(room) = self.backlog_room {
                    self.admit_file(now, expired);
                    if room == 0 {
                        self.backlog_hit = !self.file_staged.is_empty();
                        continue;
                    }
                    while let Some(unit) = self.file_staged.pop_front() {
                        if let DeliveryPolicy::DeadlineBounded { deadline } = unit.policy {
                            if deadline <= now {
                                *expired = expired.saturating_add(1);
                                continue;
                            }
                        }
                        return Some((lane, unit));
                    }
                    continue;
                }
                // Sınır kalktıysa pencereye alınmış birim önce gider (sınır yapılandırmadan
                // türer, oturum boyunca değişmez; savunma).
                if let Some(unit) = self.file_staged.pop_front() {
                    return Some((lane, unit));
                }
            }
            if lane == Lane::File && self.file_inflight.len() >= self.window {
                self.window_hit = !self.queues[lane.index()].is_empty();
                continue;
            }
            if self.span_room[lane.index()] == 0 {
                self.span_hit[lane.index()] = !self.queues[lane.index()].is_empty();
                continue;
            }
            let q = &mut self.queues[lane.index()];
            while let Some(unit) = q.pop_front() {
                if let DeliveryPolicy::DeadlineBounded { deadline } = unit.policy {
                    if deadline <= now {
                        *expired = expired.saturating_add(1);
                        continue;
                    }
                }
                return Some((lane, unit));
            }
        }
        None
    }

    /// [ŞERİT-W] FILE penceresini ayarlar (birim, ≥ 1). Daralma uçtaki birimi geri ALMAZ: pencere
    /// yeniden açılana dek yeni dosya birimi verilmez.
    pub fn set_file_window(&mut self, units: u32) {
        self.window = usize::try_from(units.max(1)).unwrap_or(usize::MAX);
    }

    /// Geçerli FILE penceresi (birim).
    #[must_use]
    pub fn file_window(&self) -> usize {
        self.window
    }

    /// [ŞERİT-AÇIKLIK] Şerit başına AÇIKLIK sınırı: alıcının kabul penceresi dolmadan şeride daha
    /// kaç birim verilebilir (`rooms`, [`Lane::ALL`] sırasıyla; pompa her tur başında yeniden
    /// kurar, verilen her birim kendi şeridininkini bir düşürür).
    ///
    /// Neden: alıcı bir şeridin birimini yalnız sıra başından [`LaneConfig::admit_widths`] içinde
    /// kabul eder. Şeridin sıra başı uzun süre eksik kalıp arkasındaki birimler teyit aldıkça şerit
    /// yeni birim vermeyi sürdürseydi, sıra başından uzaklık pencereyi aşar; alıcı o birimleri
    /// kabul etmez, ACK'lemez. Motorun uçuşu ACK almayacak birimlerle dolar, yeniden iletim önceliği
    /// onları dönüp dolaştırır, öbür şeritlerin birimleri tele çıkamaz — "akışlar birbirini
    /// bloklamaz" ihlali (ölçüm: `tests/lane_two_heads_lost.rs`, `tests/lane_span_per_lane.rs`).
    /// Açıklık sınırıyla verilen her birim alıcının penceresinin içindedir; sınıra dayanan şeridin
    /// birimleri burada bekler.
    ///
    /// [ŞERİT-KUYRUK] Bekletme kuyruğundaki dosya birimleri açıklıktan pencereye alınırken düştü;
    /// uca henüz verilmedikleri için `rooms` onları saymaz, burada düşülür.
    pub fn set_span_rooms(&mut self, rooms: [u64; 4]) {
        self.span_room = rooms;
        let file = Lane::File.index();
        self.span_room[file] = rooms[file].saturating_sub(self.file_staged.len() as u64);
        self.span_hit = [false; 4];
    }

    /// [ŞERİT-KUYRUK] Motorun gönderilmemiş birikimine (teklif kanalı + motorun gönderim kuyruğu)
    /// birikim sınırına dek daha kaç birim girebilir (`Some`), ya da sınır yok (`None`, bugünkü
    /// yol). Pompa her tur başında kurar; verilen her birim (her şerit) bir düşürür. 0 iken dosya
    /// birimi pencereye alınır ama uca verilmez; PTT, SIG ve TEXT etkilenmez.
    ///
    /// Neden: motorun gönderim kuyruğu FIFO boşalır ve şerit sırasını bilmez. Dosya penceresi
    /// büyükken (yön hızları, [`file_window_floor`]) bütün pencere motora verilirse sonradan gelen
    /// metin o dosya verisinin arkasında bekler. Bkz. [`file_backlog_bound_units`].
    pub fn set_file_backlog_room(&mut self, room: Option<u64>) {
        self.backlog_room = room;
        self.backlog_hit = false;
    }

    /// [S1b] Son pompa turunda bekleyen dosya birimi FILE penceresi dolu olduğu için verilmedi mi.
    #[must_use]
    pub fn window_hit(&self) -> bool {
        self.window_hit
    }

    /// [S1b] Pompa turu bitti: önceki turun tutma durumundan bu yana geçen süre ve kenarlar
    /// (`stats`'a yazılır; salt sayaç). `pop_next` çağrılmadıysa tur atlanır.
    fn diag_note_pump(&mut self, stats: &mut LaneStats) {
        let Some(now) = self.diag_last_now else {
            return;
        };
        let (window, backlog) = (self.window_hit, self.backlog_hit);
        if let Some((at, w0, b0)) = self.diag_prev_pump {
            let dt =
                u64::try_from(now.saturating_duration_since(at).as_nanos()).unwrap_or(u64::MAX);
            if w0 {
                stats.file_window_full_ns = stats.file_window_full_ns.saturating_add(dt);
                if !window {
                    stats.file_window_full_episodes =
                        stats.file_window_full_episodes.saturating_add(1);
                }
            }
            if b0 {
                stats.file_backlog_ns = stats.file_backlog_ns.saturating_add(dt);
                if !backlog {
                    stats.file_backlog_episodes = stats.file_backlog_episodes.saturating_add(1);
                }
            }
        }
        self.diag_prev_pump = Some((now, window, backlog));
    }

    /// Son pompa turunda pencereye alınmış dosya birimi birikim sınırı yüzünden uca verilmedi mi.
    #[must_use]
    pub fn backlog_hit(&self) -> bool {
        self.backlog_hit
    }

    /// [ŞERİT-KUYRUK] Pencere ve FILE açıklığı izin verdikçe dosya birimini şerit kuyruğundan
    /// bekletme kuyruğuna (dosya penceresi) alır; açıklık burada düşer. Süresi dolmuş
    /// `DeadlineBounded` birim çıkarılır ve sayılır.
    fn admit_file(&mut self, now: Instant, expired: &mut u64) {
        let file = Lane::File.index();
        while self.file_inflight.len() + self.file_staged.len() < self.window {
            if self.span_room[file] == 0 {
                self.span_hit[file] = !self.queues[file].is_empty();
                return;
            }
            let Some(unit) = self.queues[file].pop_front() else {
                return;
            };
            if let DeliveryPolicy::DeadlineBounded { deadline } = unit.policy {
                if deadline <= now {
                    *expired = expired.saturating_add(1);
                    continue;
                }
            }
            self.span_room[file] -= 1;
            self.file_staged.push_back(unit);
        }
        // [S1b] Pencere doldu ve şeritte bekleyen birim kaldı (salt sayaç).
        self.window_hit = !self.queues[file].is_empty();
    }

    /// Son pompa turunda şerit açıklık sınırına takıldı mı (bekleyen birimi varken).
    #[must_use]
    pub fn span_hit(&self, lane: Lane) -> bool {
        self.span_hit[lane.index()]
    }

    /// Birim uca verildi: şeridin açıklığı bir azalır; FILE ise kimliği pencereye girer.
    /// [ŞERİT-KUYRUK] Birikim sınırı etkinken motor birikimine yer bir azalır (her şerit); dosya
    /// biriminin açıklığı pencereye alınırken zaten düşmüştü.
    pub fn on_given(&mut self, lane: Lane, unit_id: u64) {
        if let Some(room) = self.backlog_room.as_mut() {
            *room = room.saturating_sub(1);
        }
        if !(lane == Lane::File && self.backlog_room.is_some()) {
            let room = &mut self.span_room[lane.index()];
            *room = room.saturating_sub(1);
        }
        if lane == Lane::File {
            self.file_inflight.insert(unit_id);
        }
    }

    /// Birim teyidi (veri yolunun ilk-ACK olayı). Pencereden düştüyse `true`.
    pub fn on_acked(&mut self, unit_id: u64) -> bool {
        self.file_inflight.remove(&unit_id)
    }

    /// Uca verilecek birim yok: şerit kuyrukları ve dosya penceresinin bekletme kuyruğu boş
    /// (uca verilmiş birim ucundur, sayılmaz).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.queues.iter().all(VecDeque::is_empty) && self.file_staged.is_empty()
    }

    /// Şerit kuyruklarında bekleyen (pencereye alınmamış) birim sayısı.
    #[must_use]
    pub fn len(&self) -> usize {
        self.queues.iter().map(VecDeque::len).sum()
    }

    /// Şeridin bekleyen birim sayısı.
    #[must_use]
    pub fn lane_len(&self, lane: Lane) -> usize {
        self.queues[lane.index()].len()
    }

    /// FILE penceresindeki birim sayısı: uca verilmiş teyitsizler ve [ŞERİT-KUYRUK] pencereye
    /// alınıp motorun birikimi yüzünden bekletilenler ([`Self::file_staged`]).
    #[must_use]
    pub fn file_inflight(&self) -> usize {
        self.file_inflight.len() + self.file_staged.len()
    }

    /// [ŞERİT-KUYRUK] Dosya penceresine alınmış, uca henüz verilmemiş birim sayısı.
    #[must_use]
    pub fn file_staged(&self) -> usize {
        self.file_staged.len()
    }
}

/// Adaptörün şerit durumu: yapılandırma, oturum başına şeritler, sayaçlar.
#[derive(Debug)]
pub struct LaneState {
    cfg: LaneConfig,
    sessions: BTreeMap<SessionHandle, SessionLanes>,
    stats: LaneStats,
}

impl LaneState {
    /// Boş durum.
    #[must_use]
    pub fn new(cfg: LaneConfig) -> Self {
        Self {
            cfg,
            sessions: BTreeMap::new(),
            stats: LaneStats::default(),
        }
    }

    /// Yapılandırma.
    #[must_use]
    pub fn config(&self) -> &LaneConfig {
        &self.cfg
    }

    /// Sayaçlar.
    #[must_use]
    pub fn stats(&self) -> LaneStats {
        self.stats
    }

    /// Birimi oturumun şeridine koyar (oturumun şeritleri ilk birimde açılır).
    ///
    /// # Errors
    /// [`LaneFull`] — şerit tavanda.
    pub fn enqueue(&mut self, session: SessionHandle, unit: QueuedUnit) -> Result<(), LaneFull> {
        let lane = Lane::of(unit.class);
        let cfg = self.cfg;
        let lanes = self
            .sessions
            .entry(session)
            .or_insert_with(|| SessionLanes::new(&cfg));
        match lanes.push(unit) {
            Ok(_) => {
                self.stats.accepted[lane.index()] += 1;
                Ok(())
            }
            Err(LaneFull) => {
                self.stats.refused[lane.index()] += 1;
                Err(LaneFull)
            }
        }
    }

    /// Oturumun sıradaki birimi ([`SessionLanes::pop_next`]); süresi dolanlar sayılır.
    pub fn pop_next(&mut self, session: SessionHandle, now: Instant) -> Option<(Lane, QueuedUnit)> {
        let lanes = self.sessions.get_mut(&session)?;
        lanes.pop_next(now, &mut self.stats.lane_expired)
    }

    /// Yapılandırmadaki FILE penceresi (birim; yol-tabanlı pencerenin tabanı).
    #[must_use]
    pub fn configured_file_window(&self) -> u32 {
        self.cfg.file_window_units
    }

    /// [ŞERİT-W] Oturumun FILE penceresini ayarlar ([`SessionLanes::set_file_window`]).
    pub fn set_file_window(&mut self, session: SessionHandle, units: u32) {
        if let Some(lanes) = self.sessions.get_mut(&session) {
            lanes.set_file_window(units);
        }
    }

    /// [ŞERİT-AÇIKLIK] Oturumun şerit başına açıklık sınırı ([`SessionLanes::set_span_rooms`]).
    pub fn set_span_rooms(&mut self, session: SessionHandle, rooms: [u64; 4]) {
        if let Some(lanes) = self.sessions.get_mut(&session) {
            lanes.set_span_rooms(rooms);
        }
    }

    /// [ŞERİT-KUYRUK] Oturumun motor birikimi yeri ([`SessionLanes::set_file_backlog_room`]).
    pub fn set_file_backlog_room(&mut self, session: SessionHandle, room: Option<u64>) {
        if let Some(lanes) = self.sessions.get_mut(&session) {
            lanes.set_file_backlog_room(room);
        }
    }

    /// [ŞERİT-AÇIKLIK] Pompa turu bitti: açıklık sınırına takılan şeritler ve [ŞERİT-KUYRUK]
    /// birikim sınırında bekletilen dosya birimi sayılır.
    pub fn note_pump_done(&mut self, session: SessionHandle) {
        if let Some(lanes) = self.sessions.get_mut(&session) {
            for lane in Lane::ALL {
                if lanes.span_hit(lane) {
                    self.stats.span_blocked[lane.index()] += 1;
                }
            }
            if lanes.backlog_hit() {
                self.stats.file_backlog_held += 1;
            }
            if lanes.window_hit() {
                self.stats.file_window_full_held += 1;
            }
            lanes.diag_note_pump(&mut self.stats);
        }
    }

    /// Birim uca verildi.
    pub fn on_given(&mut self, session: SessionHandle, lane: Lane, unit_id: u64) {
        self.stats.given[lane.index()] += 1;
        if let Some(lanes) = self.sessions.get_mut(&session) {
            lanes.on_given(lane, unit_id);
        }
    }

    /// Uç geri bastı: birim şeridinin başına döner.
    pub fn push_front(&mut self, session: SessionHandle, lane: Lane, unit: QueuedUnit) {
        if let Some(lanes) = self.sessions.get_mut(&session) {
            lanes.push_front(lane, unit);
        }
    }

    /// Birimin deadline'ı şeritten uca verilirken doldu (uç `DeadlineExpired`); `lane_expired`.
    pub fn on_expired(&mut self) {
        self.stats.lane_expired += 1;
    }

    /// Uç, şeritten verilen birimi geri basma dışı bir hatayla reddetti.
    pub fn on_give_failed(&mut self) {
        self.stats.give_failed += 1;
    }

    /// Teyit olayı.
    pub fn on_acked(&mut self, session: SessionHandle, unit_id: u64) {
        self.stats.acks_drained += 1;
        if let Some(lanes) = self.sessions.get_mut(&session) {
            if lanes.on_acked(unit_id) {
                self.stats.file_acked += 1;
            }
        }
    }

    /// Etkin olmayan oturumların şeritlerini bırakır; bekleyen birimleri `lane_dropped`'ta sayılır.
    pub fn retain_active(&mut self, mut active: impl FnMut(SessionHandle) -> bool) {
        let dropped = &mut self.stats.lane_dropped;
        self.sessions.retain(|&h, lanes| {
            let keep = active(h);
            if !keep {
                // [ŞERİT-KUYRUK] Pencereye alınıp uca verilmemiş dosya birimleri de düşer.
                *dropped = dropped.saturating_add((lanes.len() + lanes.file_staged()) as u64);
            }
            keep
        });
    }

    /// Şeritlerinde bekleyen birim olan oturumlar.
    #[must_use]
    pub fn sessions_with_work(&self) -> Vec<SessionHandle> {
        self.sessions
            .iter()
            .filter(|(_, l)| !l.is_empty())
            .map(|(&h, _)| h)
            .collect()
    }

    /// Oturumun şeritleri boş mu (şeridi hiç açılmadıysa da boş).
    #[must_use]
    pub fn is_empty(&self, session: SessionHandle) -> bool {
        self.sessions
            .get(&session)
            .is_none_or(SessionLanes::is_empty)
    }

    /// Oturumun şeritleri (gözlem; yalnız okuma).
    #[must_use]
    pub fn session(&self, session: SessionHandle) -> Option<&SessionLanes> {
        self.sessions.get(&session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const UNIT_BYTES: u64 = 1013;

    fn unit(class: TrafficClass, tag: u8) -> QueuedUnit {
        QueuedUnit {
            bytes: vec![tag],
            compression_policy: CompressionPolicy::Never,
            policy: DeliveryPolicy::Reliable,
            class,
        }
    }

    /// Pompa modeli: uç her birimi kabul eder ve sırayla kimlik verir (veri yolu `next_unit`).
    fn drain(l: &mut SessionLanes, now: Instant, next_id: &mut u64) -> Vec<(Lane, u8, u64)> {
        let mut out = Vec::new();
        let mut expired = 0;
        while let Some((lane, u)) = l.pop_next(now, &mut expired) {
            let id = *next_id;
            *next_id += 1;
            l.on_given(lane, id);
            out.push((lane, u.bytes[0], id));
        }
        out
    }

    /// [S1b] Pencere dolu ve birikim sınırı: tutma süresi iki pompa arası `Instant` farkından, epizot
    /// yalnız tutma kalkınca; pompa sıklığı (tutma sürerken ek pompa turları) süreyi ve epizot sayısını
    /// değiştirmez. Sayaçlar karar okumaz: aynı girdiyle sayaçlı ve sayaçsız sıra aynıdır.
    #[test]
    fn s1b_window_full_and_backlog_counters_are_time_and_edge_based() {
        let run = |extra_pumps: u32| {
            let mut st = LaneState::new(LaneConfig {
                file_window_units: 2,
                caps: [64, 64, 256, 32],
                admit_widths: DEFAULT_ADMIT_WIDTHS,
            });
            let h = SessionHandle::from_raw(7);
            for i in 0..4u8 {
                st.enqueue(h, unit(TrafficClass::Bk, i))
                    .expect("tavan altı");
            }
            let t0 = Instant::now();
            let mut given = Vec::new();
            let pump = |st: &mut LaneState, at: Instant, given: &mut Vec<u64>| {
                while let Some((lane, _)) = st.pop_next(h, at) {
                    let id = given.len() as u64;
                    st.on_given(h, lane, id);
                    given.push(id);
                }
                st.note_pump_done(h);
            };
            // 0 ms: iki birim verilir, pencere dolar (iki birim bekler).
            pump(&mut st, t0, &mut given);
            // Tutma sürerken ek pompa turları (sıklık farkı).
            for k in 1..=extra_pumps {
                pump(
                    &mut st,
                    t0 + Duration::from_millis(u64::from(k) * 100 / u64::from(extra_pumps + 1)),
                    &mut given,
                );
            }
            // 100 ms: iki teyit pencereyi açar; kalan iki birim verilir.
            st.on_acked(h, 0);
            st.on_acked(h, 1);
            pump(&mut st, t0 + Duration::from_millis(100), &mut given);
            (st.stats(), given)
        };
        let (a, ga) = run(0);
        let (b, gb) = run(9);
        assert_eq!(ga, gb, "sayaçlar sırayı değiştirmez");
        assert_eq!(a.file_window_full_ns, 100_000_000);
        assert_eq!(
            b.file_window_full_ns, a.file_window_full_ns,
            "süre pompa sıklığından bağımsız"
        );
        assert_eq!(a.file_window_full_episodes, 1);
        assert_eq!(
            b.file_window_full_episodes, 1,
            "epizot yalnız tutma kalkınca"
        );
        assert_eq!(a.file_window_full_held, 1);
        assert_eq!(
            b.file_window_full_held, 10,
            "tur sayısı sıklığa ölçeklenir (ayrı alan)"
        );
        assert_eq!(a.file_backlog_episodes, 0);
    }

    #[test]
    fn t_l1_acceptance_order_is_ptt_sig_text_file() {
        let mut l = SessionLanes::new(&LaneConfig::default());
        for (i, class) in [
            TrafficClass::Bk,
            TrafficClass::Be,
            TrafficClass::Sig,
            TrafficClass::VoRel,
            TrafficClass::Ctrl,
            TrafficClass::Vo,
        ]
        .into_iter()
        .enumerate()
        {
            l.push(unit(class, i as u8)).expect("tavan altı");
        }
        let mut id = 0;
        let got: Vec<(Lane, u8)> = drain(&mut l, Instant::now(), &mut id)
            .into_iter()
            .map(|(lane, tag, _)| (lane, tag))
            .collect();
        assert_eq!(
            got,
            [
                (Lane::Ptt, 3),
                (Lane::Ptt, 5),
                (Lane::Sig, 2),
                (Lane::Text, 1),
                (Lane::Text, 4),
                (Lane::File, 0),
            ],
            "kabul sırası PTT > SIG > TEXT > FILE; şerit içi FIFO"
        );
    }

    #[test]
    fn t_l2_file_window_limits_unacked_units_and_ack_releases_one() {
        let cfg = LaneConfig {
            file_window_units: 5,
            caps: [64, 64, 256, 32],
            admit_widths: DEFAULT_ADMIT_WIDTHS,
        };
        let mut l = SessionLanes::new(&cfg);
        for i in 0..20u8 {
            l.push(unit(TrafficClass::Bk, i)).expect("tavan altı");
        }
        let mut id = 100;
        let first = drain(&mut l, Instant::now(), &mut id);
        assert_eq!(first.len(), 5, "teyit yokken uca en çok W = 5 dosya birimi");
        assert_eq!(l.file_inflight(), 5);
        assert!(
            drain(&mut l, Instant::now(), &mut id).is_empty(),
            "pencere dolu"
        );
        assert!(
            l.on_acked(first[0].2),
            "ilk birimin teyidi pencereden düşer"
        );
        assert!(!l.on_acked(first[0].2), "aynı teyit ikinci kez düşürmez");
        let next = drain(&mut l, Instant::now(), &mut id);
        assert_eq!(next.len(), 1, "bir teyit → bir birim daha");
        assert_eq!(next[0].1, 5, "sıra korunur");
        // TEXT pencereden etkilenmez.
        l.push(unit(TrafficClass::Be, 0xEE)).expect("tavan altı");
        let text = drain(&mut l, Instant::now(), &mut id);
        assert_eq!(text.len(), 1);
        assert_eq!(text[0].0, Lane::Text);
    }

    /// T-L3: teyit kanalı (veri yolu: `mpsc::channel(4096)` + `try_send`, dolunca olay düşer)
    /// boşaltılmazsa 4096 teyitten sonra FILE teyitleri kaybolur ve pencere KİLİTLENİR;
    /// her pompa turunda boşaltılırsa ≥ 5000 birimlik akış takılmadan biter.
    #[test]
    fn t_l3_ack_channel_drain_prevents_window_lock_past_4096() {
        fn run(drain_acks: bool) -> (usize, bool) {
            const ACK_CHANNEL: usize = 4096;
            const TOTAL: usize = 5000;
            let (tx, mut rx) = tokio::sync::mpsc::channel::<u64>(ACK_CHANNEL);
            let mut l = SessionLanes::new(&LaneConfig::default());
            let mut next_id = 0u64;
            let mut text_left = TOTAL;
            let mut file_left = TOTAL;
            let mut file_done = 0usize;
            let mut turns = 0usize;
            let mut expired = 0;
            // Her turda: 1 TEXT + 1 FILE sunulur; uca verilen her birim aynı turda teyit alır
            // (veri yolu `try_send`). Boşaltma açıksa tur başında kanal okunur.
            while file_done < TOTAL && turns < 4 * TOTAL {
                turns += 1;
                if drain_acks {
                    while let Ok(id) = rx.try_recv() {
                        if l.on_acked(id) {
                            file_done += 1;
                        }
                    }
                }
                if text_left > 0 && l.push(unit(TrafficClass::Be, 0)).is_ok() {
                    text_left -= 1;
                }
                if file_left > 0 && l.push(unit(TrafficClass::Bk, 1)).is_ok() {
                    file_left -= 1;
                }
                while let Some((lane, _)) = l.pop_next(Instant::now(), &mut expired) {
                    let id = next_id;
                    next_id += 1;
                    l.on_given(lane, id);
                    let _ = tx.try_send(id); // dolunca SESSİZCE düşer (runtime.rs:2136/2145)
                }
                if !drain_acks && l.file_inflight() >= DEFAULT_FILE_WINDOW_UNITS as usize {
                    // Boşaltma yok: pencere teyitsiz kalır.
                    return (file_done, true);
                }
            }
            (file_done, file_done < TOTAL)
        }
        let (done, stuck) = run(true);
        assert!(
            !stuck && done == 5000,
            "boşaltma açık: takılma yok ({done})"
        );
        let (_, stuck_off) = run(false);
        assert!(
            stuck_off,
            "boşaltma kapalı: pencere kilitlenir (eski davranış)"
        );
    }

    /// T-L3 ek: teyitler GEÇ okunursa (kanal 4096'yı aşacak kadar biriktikten sonra) FILE
    /// teyitleri düşmüştür ve pencere kalıcı kilitlenir — boşaltmanın her turda olması şart.
    #[test]
    fn t_l3_late_drain_after_overflow_locks_the_window() {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<u64>(4096);
        let mut l = SessionLanes::new(&LaneConfig::default());
        let mut expired = 0;
        let mut id = 0u64;
        // 4096 TEXT teyidi kanalı doldurur …
        for _ in 0..4096 {
            l.push(unit(TrafficClass::Be, 0)).ok();
            let (lane, _) = l.pop_next(Instant::now(), &mut expired).expect("TEXT");
            l.on_given(lane, id);
            assert!(tx.try_send(id).is_ok());
            id += 1;
        }
        // … sonra W dosya birimi verilir; teyitleri dolu kanalda düşer.
        for _ in 0..5 {
            l.push(unit(TrafficClass::Bk, 1)).expect("tavan altı");
        }
        while let Some((lane, _)) = l.pop_next(Instant::now(), &mut expired) {
            l.on_given(lane, id);
            assert!(tx.try_send(id).is_err(), "kanal dolu: olay düşer");
            id += 1;
        }
        while let Ok(a) = rx.try_recv() {
            l.on_acked(a);
        }
        assert_eq!(l.file_inflight(), 5, "düşen teyit pencereyi asla bırakmaz");
    }

    #[test]
    fn t_l4_lane_is_read_from_class_only_not_bytes() {
        let mut l = SessionLanes::new(&LaneConfig::default());
        let same = |class| QueuedUnit {
            bytes: vec![0x01, 0x02, 0x03],
            compression_policy: CompressionPolicy::Never,
            policy: DeliveryPolicy::Reliable,
            class,
        };
        let lanes: Vec<Lane> = TrafficClass::ALL
            .into_iter()
            .map(|c| l.push(same(c)).expect("tavan altı"))
            .collect();
        assert_eq!(
            lanes,
            [
                Lane::Text,
                Lane::Text,
                Lane::Sig,
                Lane::File,
                Lane::Ptt,
                Lane::Ptt
            ],
            "aynı bayt, farklı sınıf → farklı şerit"
        );
    }

    #[test]
    fn t_l5_full_lane_refuses_and_memory_is_bounded_by_cap() {
        let cfg = LaneConfig {
            file_window_units: 1,
            caps: [2, 1, 3, 2],
            admit_widths: DEFAULT_ADMIT_WIDTHS,
        };
        let mut st = LaneState::new(cfg);
        let h = SessionHandle::from_raw(9);
        for _ in 0..3 {
            assert_eq!(st.enqueue(h, unit(TrafficClass::Be, 0)), Ok(()));
        }
        assert_eq!(st.enqueue(h, unit(TrafficClass::Be, 0)), Err(LaneFull));
        assert_eq!(st.enqueue(h, unit(TrafficClass::Ctrl, 0)), Err(LaneFull));
        assert_eq!(st.enqueue(h, unit(TrafficClass::VoRel, 0)), Ok(()));
        assert_eq!(st.session(h).map(SessionLanes::len), Some(4));
        assert_eq!(st.session(h).map(|l| l.lane_len(Lane::Text)), Some(3));
        let s = st.stats();
        assert_eq!(s.accepted, [1, 0, 3, 0]);
        assert_eq!(s.refused, [0, 0, 2, 0]);
    }

    /// [ŞERİT-W] Yol-tabanlı pencere: ölçüm yoksa taban; BDP büyüdükçe pencere ≈ 2·BDP/S; taban
    /// ve tavan korunur.
    #[test]
    fn path_window_tracks_two_bdp_between_floor_and_cap() {
        const MS: u64 = 1_000_000;
        // Ölçüm yok → yapılandırma tabanı.
        assert_eq!(file_window_for_path(5, UNIT_BYTES, 0, 300 * MS), 5);
        assert_eq!(file_window_for_path(5, UNIT_BYTES, 12_500, 0), 5);
        assert_eq!(file_window_for_path(5, 0, 12_500, 300 * MS), 5);
        // Gösterim profili 12,5 kB/s × 300 ms: BDP 3750 B → ⌈7500/1013⌉ = 8.
        assert_eq!(file_window_for_path(5, UNIT_BYTES, 12_500, 300 * MS), 8);
        // Düşük bant 25 B/s × 1 s: BDP 25 B → 1 < taban → 5.
        assert_eq!(file_window_for_path(5, UNIT_BYTES, 25, 1_000 * MS), 5);
        // İyi bant 1 MB/s × 100 ms: BDP 100 kB → ⌈200 000/1013⌉ = 198. Sabit W = 5 burada dosyayı
        // 5·1013 B / 0,1 s ≈ 50 kB/s'de tavanlardı.
        assert_eq!(
            file_window_for_path(5, UNIT_BYTES, 1_000_000, 100 * MS),
            198
        );
        assert!(!file_window_covers_bdp(5, UNIT_BYTES, 1_000_000, 100));
        assert!(file_window_covers_bdp(198, UNIT_BYTES, 1_000_000, 100));
        // Tavan.
        assert_eq!(
            file_window_for_path(5, UNIT_BYTES, 100_000_000, 1_000 * MS),
            MAX_FILE_WINDOW_UNITS
        );
        // Taban 0 → 1 (pencere asla kapanmaz).
        assert_eq!(file_window_for_path(0, UNIT_BYTES, 0, 0), 1);
    }

    /// [ASİMETRİK-YOL] Profil penceresi dosya penceresinin tabanını kurar: 12,5 kB/s ileri, 62 B/s
    /// dönüş profilinde gönderici ilk penceresi 67 500 B → ⌈67 500/1013⌉ = 67 birim; BDP
    /// penceresi (ölçülen BtlBw × RTprop) bunun altındaysa taban kazanır, üstündeyse BDP. Profil
    /// yoksa (`None`) taban yapılandırmadır (bugünkü yol).
    #[test]
    fn profile_window_sets_the_file_window_floor() {
        const MS: u64 = 1_000_000;
        assert_eq!(file_window_floor(5, UNIT_BYTES, None), 5);
        assert_eq!(file_window_floor(5, 0, Some(67_500)), 5);
        assert_eq!(file_window_floor(5, UNIT_BYTES, Some(67_500)), 67);
        // Profil penceresi küçükse yapılandırma tabanı kalır.
        assert_eq!(file_window_floor(5, UNIT_BYTES, Some(2 * UNIT_BYTES)), 5);
        // Tavan.
        assert_eq!(
            file_window_floor(5, UNIT_BYTES, Some(u64::MAX)),
            MAX_FILE_WINDOW_UNITS
        );
        // BDP ile birlikte: ölçüm yokken ve ACK saatli düşük örnekte (1 kB/s × 1 s) taban; BDP
        // tabanı aşınca (1 MB/s × 100 ms → 198) BDP.
        let floor = file_window_floor(5, UNIT_BYTES, Some(67_500));
        assert_eq!(file_window_for_path(floor, UNIT_BYTES, 0, 0), 67);
        assert_eq!(
            file_window_for_path(floor, UNIT_BYTES, 1_000, 1_000 * MS),
            67
        );
        assert_eq!(
            file_window_for_path(floor, UNIT_BYTES, 1_000_000, 100 * MS),
            198
        );
    }

    /// [ŞERİT-KUYRUK] Birikim sınırı: en az 2 birim; hızlı yukarı yönde 40 ms'lik veri; tavan.
    #[test]
    fn backlog_bound_is_two_units_or_forty_ms_of_uplink() {
        // S1 hücresi (12,5 kB/s): 40 ms = 500 B < 1 birim → 2.
        assert_eq!(file_backlog_bound_units(UNIT_BYTES, 12_500), 2);
        assert_eq!(file_backlog_bound_units(UNIT_BYTES, 0), 2);
        assert_eq!(file_backlog_bound_units(0, 12_500), 2);
        // 1 MB/s: 40 kB → ⌈40 000/1013⌉ = 40.
        assert_eq!(file_backlog_bound_units(UNIT_BYTES, 1_000_000), 40);
        assert_eq!(
            file_backlog_bound_units(UNIT_BYTES, u64::MAX),
            u64::from(MAX_FILE_WINDOW_UNITS)
        );
    }

    fn file_cfg(window: u32) -> LaneConfig {
        LaneConfig {
            file_window_units: window,
            caps: [64, 64, 256, 64],
            admit_widths: DEFAULT_ADMIT_WIDTHS,
        }
    }

    /// [ŞERİT-KUYRUK] Birikim sınırı dosya birimini pencereye alır ama motora vermez; metin hep
    /// verilir; pencere boyu (uçuş + bekletilen) değişmez.
    #[test]
    fn backlog_room_holds_file_units_in_the_window_but_never_text() {
        let mut l = SessionLanes::new(&file_cfg(10));
        for i in 0..6u8 {
            l.push(unit(TrafficClass::Bk, i)).expect("tavan altı");
        }
        l.push(unit(TrafficClass::Be, 0xEE)).expect("tavan altı");
        l.set_file_backlog_room(Some(2));
        let mut id = 0;
        let got = drain(&mut l, Instant::now(), &mut id);
        assert_eq!(
            got.iter().map(|g| (g.0, g.1)).collect::<Vec<_>>(),
            [(Lane::Text, 0xEE), (Lane::File, 0)],
            "metin önce; yer 2: metin + 1 dosya birimi"
        );
        assert!(l.backlog_hit(), "dosya birimi bekletildi");
        assert_eq!(l.file_staged(), 5, "kalan 5 dosya birimi pencerede bekler");
        assert_eq!(l.file_inflight(), 6, "pencere: 1 uçta + 5 bekletilen");
        assert_eq!(l.len(), 0, "şerit kuyruğu boş");
        assert!(!l.is_empty(), "bekletilen birim iş sayılır");
        // Yer 0: metin yine verilir, dosya verilmez.
        l.set_file_backlog_room(Some(0));
        l.push(unit(TrafficClass::Be, 0xEF)).expect("tavan altı");
        let got = drain(&mut l, Instant::now(), &mut id);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].0, got[0].1), (Lane::Text, 0xEF));
        // Yer açılınca sıra korunarak verilir.
        l.set_file_backlog_room(Some(3));
        let got = drain(&mut l, Instant::now(), &mut id);
        assert_eq!(
            got.iter().map(|g| g.1).collect::<Vec<_>>(),
            [1, 2, 3],
            "şerit içi sıra"
        );
        assert_eq!(l.file_inflight(), 6);
        // Sınır kalkınca (yapılandırma; savunma) bekletilenler gider.
        l.set_file_backlog_room(None);
        let got = drain(&mut l, Instant::now(), &mut id);
        assert_eq!(got.iter().map(|g| g.1).collect::<Vec<_>>(), [4, 5]);
        assert!(l.is_empty());
    }

    /// [ŞERİT-KUYRUK] Pencereye alım pencere ve FILE açıklığıyla sınırlıdır; bekletilenler
    /// açıklıktan düşülür; geri basılan dosya birimi bekletme kuyruğunun başına döner.
    #[test]
    fn backlog_admission_respects_window_span_and_push_front() {
        let mut l = SessionLanes::new(&file_cfg(3));
        for i in 0..6u8 {
            l.push(unit(TrafficClass::Bk, i)).expect("tavan altı");
        }
        l.set_file_backlog_room(Some(0));
        let mut id = 0;
        assert!(drain(&mut l, Instant::now(), &mut id).is_empty());
        assert_eq!((l.file_staged(), l.len()), (3, 3), "pencere 3");
        // Açıklık: FILE için 4 yer, 3'ü bekletilenlerce kullanılmış.
        l.set_span_rooms([u64::MAX, u64::MAX, u64::MAX, 4]);
        l.set_file_window(10);
        assert!(drain(&mut l, Instant::now(), &mut id).is_empty());
        assert_eq!(
            l.file_staged(),
            4,
            "açıklık 4: yalnız bir birim daha alındı"
        );
        assert!(l.span_hit(Lane::File));
        // Yer açılır; uç geri basar → birim bekletme kuyruğunun başına döner.
        l.set_file_backlog_room(Some(1));
        let mut exp = 0;
        let (lane, u) = l.pop_next(Instant::now(), &mut exp).expect("dosya");
        assert_eq!((lane, u.bytes[0]), (Lane::File, 0));
        l.push_front(lane, u);
        assert_eq!(l.file_staged(), 4);
        let got = drain(&mut l, Instant::now(), &mut id);
        assert_eq!(got.iter().map(|g| g.1).collect::<Vec<_>>(), [0]);
    }

    /// [ŞERİT-KUYRUK] Bekletilirken süresi dolan birim verilmez, sayılır; oturum düşünce
    /// bekletilenler de sayılır; sınır yokken bekletme olmaz (bugünkü yol).
    #[test]
    fn backlog_staged_units_expire_and_drop_and_none_never_stages() {
        let t0 = Instant::now();
        let mut l = SessionLanes::new(&file_cfg(5));
        let mut u = unit(TrafficClass::Bk, 7);
        u.policy = DeliveryPolicy::DeadlineBounded {
            deadline: t0 + Duration::from_millis(10),
        };
        l.push(u).expect("tavan altı");
        l.push(unit(TrafficClass::Bk, 8)).expect("tavan altı");
        l.set_file_backlog_room(Some(0));
        let mut exp = 0;
        assert!(l.pop_next(t0, &mut exp).is_none());
        assert_eq!(l.file_staged(), 2);
        l.set_file_backlog_room(Some(2));
        let got = l.pop_next(t0 + Duration::from_millis(10), &mut exp);
        assert_eq!(exp, 1, "bekletilirken süresi doldu");
        assert_eq!(got.map(|(_, u)| u.bytes[0]), Some(8));

        let mut st = LaneState::new(file_cfg(5));
        let h = SessionHandle::from_raw(3);
        for i in 0..4 {
            st.enqueue(h, unit(TrafficClass::Bk, i))
                .expect("tavan altı");
        }
        st.set_file_backlog_room(h, Some(0));
        assert!(st.pop_next(h, t0).is_none());
        st.note_pump_done(h);
        assert_eq!(st.stats().file_backlog_held, 1);
        assert_eq!(st.session(h).map(SessionLanes::file_staged), Some(4));
        st.retain_active(|_| false);
        assert_eq!(st.stats().lane_dropped, 4, "bekletilenler de düşer");

        let mut l = SessionLanes::new(&file_cfg(5));
        for i in 0..8u8 {
            l.push(unit(TrafficClass::Bk, i)).expect("tavan altı");
        }
        let mut id = 0;
        assert_eq!(drain(&mut l, t0, &mut id).len(), 5, "sınır yok: W kadar");
        assert_eq!((l.file_staged(), l.len(), l.file_inflight()), (0, 3, 5));
    }

    /// [ŞERİT-W] Pencere ayarı: büyüyünce bekleyen dosya birimleri verilir, daralınca uçtaki birim
    /// geri alınmaz ama yeni birim verilmez.
    #[test]
    fn set_file_window_opens_and_closes_the_file_lane() {
        let cfg = LaneConfig {
            file_window_units: 2,
            caps: [64, 64, 256, 32],
            admit_widths: DEFAULT_ADMIT_WIDTHS,
        };
        let mut s = SessionLanes::new(&cfg);
        for i in 0..6 {
            s.push(unit(TrafficClass::Bk, i)).expect("yer var");
        }
        let now = Instant::now();
        let mut exp = 0;
        let mut given = 0u64;
        while let Some((lane, _)) = s.pop_next(now, &mut exp) {
            s.on_given(lane, given);
            given += 1;
        }
        assert_eq!(given, 2, "W = 2");
        s.set_file_window(5);
        while let Some((lane, _)) = s.pop_next(now, &mut exp) {
            s.on_given(lane, given);
            given += 1;
        }
        assert_eq!(given, 5, "W = 5'e büyüdü");
        s.set_file_window(1);
        assert!(
            s.pop_next(now, &mut exp).is_none(),
            "5 uçta, W = 1: yeni birim yok"
        );
        assert_eq!(s.file_window(), 1);
    }

    #[test]
    fn t_l9_default_window_covers_one_bdp_and_three_does_not() {
        let cfg = LaneConfig::default();
        assert_eq!(cfg.file_window_units, 5);
        assert!(file_window_covers_bdp(
            cfg.file_window_units,
            UNIT_BYTES,
            GOSTER_BOTTLENECK_BYTES_PER_S,
            GOSTER_RTT_MS
        ));
        assert!(
            file_window_covers_bdp(4, UNIT_BYTES, 12_500, 300),
            "W = 4 alt sınır (4052 B ≥ 3750 B)"
        );
        assert!(
            !file_window_covers_bdp(3, UNIT_BYTES, 12_500, 300),
            "W = 3 (3039 B) BDP'yi tutmaz"
        );
        assert_eq!(cfg.caps, [64, 64, 256, 10], "FILE tavanı 2·W");
        assert_eq!(cfg.validate(1024), Ok(()));
    }

    #[test]
    fn lane_config_validation_is_typed() {
        assert_eq!(
            LaneConfig::with_file_window(0).validate(1024),
            Err(LaneConfigError::ZeroWindow)
        );
        let mut c = LaneConfig::default();
        c.caps[1] = 0;
        assert_eq!(
            c.validate(1024),
            Err(LaneConfigError::ZeroCap { lane: Lane::Sig })
        );
        let c = LaneConfig::default();
        assert_eq!(
            c.validate(100),
            Err(LaneConfigError::CapsExceedOfferQueue {
                total: 394,
                offer_queue: 100
            })
        );
    }

    #[test]
    fn t_l10_expired_deadline_unit_is_dropped_and_counted_before_give() {
        let mut l = SessionLanes::new(&LaneConfig::default());
        let t0 = Instant::now();
        let mut u = unit(TrafficClass::Be, 7);
        u.policy = DeliveryPolicy::DeadlineBounded {
            deadline: t0 + Duration::from_millis(10),
        };
        l.push(u).expect("tavan altı");
        l.push(unit(TrafficClass::Be, 8)).expect("tavan altı");
        let mut expired = 0;
        let got = l.pop_next(t0 + Duration::from_millis(10), &mut expired);
        assert_eq!(expired, 1, "süresi dolan birim sayıldı");
        assert_eq!(
            got.map(|(_, u)| u.bytes[0]),
            Some(8),
            "uca yalnız canlı birim"
        );
    }

    #[test]
    fn retain_active_drops_and_counts_pending_units() {
        let mut st = LaneState::new(LaneConfig::default());
        let (a, b) = (SessionHandle::from_raw(1), SessionHandle::from_raw(2));
        st.enqueue(a, unit(TrafficClass::Bk, 0))
            .expect("tavan altı");
        st.enqueue(a, unit(TrafficClass::Be, 0))
            .expect("tavan altı");
        st.enqueue(b, unit(TrafficClass::Be, 0))
            .expect("tavan altı");
        st.retain_active(|h| h == b);
        assert!(st.is_empty(a));
        assert!(!st.is_empty(b));
        assert_eq!(st.stats().lane_dropped, 2);
        assert_eq!(st.sessions_with_work(), [b]);
    }
}
