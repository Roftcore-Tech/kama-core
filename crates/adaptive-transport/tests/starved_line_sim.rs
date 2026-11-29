//! [İŞ-34] Geri bildirimi aç profilde hat korumasının karar girdisi (ölçüm aralığı) ve beş PTT
//! iletiminin kaybı: ayrık olaylı, deterministik benzetim (1 ms adım; gerçek `Sender` + gerçek
//! `Receiver`; ürünün geri bildirimi aç profil kurulumu 12 500 / 62 B/s).
//!
//! # Düzenek
//!
//! * İleri hat: hız çizelgesi (serileşme başladığı andaki hız), sınırlı FIFO, 300 ms yayılım,
//!   serileşmeden sonra tohumlu rastgele kayıp (LCG), isteğe bağlı yeniden sıralama (alıcıda bir
//!   datagram bir sonrakinden sonra işlenir) ve hedefli kayıp (bir birimin ilk `n` iletimi).
//! * Dönüş hattı: 62 B/s serileşme, gecikme çizelgesi (varışlar FIFO kalır).
//! * Alıcının ACK bütçesi dönüş hızından ayrı verilebilir (`ack_return_bw`): bitmap kolunun sık
//!   ACK'leri (ürün testi, dönüş-gecikmesi hücresi: ACK aralığı ≈ 1,2–2,5 s).
//! * Ölçüm aralığı (sözleşme #175 7067964700 §2) ve çift alt sınırı (`pair_rate`): bu düzenek
//!   alıcının yerine hesaplar (alıcı tarafı `receiver.rs` koordinatörün işidir), alıcının bugünkü
//!   kuralıyla (`RxMirror`; İŞ-35 gece hizası: aralık bir ACK geriden, `[span_first, largest]`; önceki
//!   düzenek iki ACK geriden kuruyordu ve `pair_rate` vermiyordu). `no_interval` belirli bir zaman
//!   aralığında alıcının çıkardığı ACK'lerin ölçümünü siler (aralık kipinde ölçümsüz ACK dizisi).
//!   Gönderici girdisi ürün çalışma zamanının sırasıyla `Sender::note_ack_pair_rate`,
//!   `Sender::note_ack_forward_interval` (sözleşme §3).
//!   `interval = false` kolu bu çağrıları yapmaz: eski cephe tahmincisi (karşı-olgu).
//!
//! # Ölçülen
//!
//! Darboğazda her datagramın kuyruk beklemesi ve kuyrukta düşmeler, korumanın hız tahmininin
//! zaman izi, PTT demetlerinin SIRALI teslim gecikmesi (ürün PTT şeridi sıralıdır), metnin
//! gecikmesi, dosyanın bitişi, ileri hatta PTT tel baytı.
//!
//! [İŞ-35 AÇIK 2] PTT koruması tükendiğinde kurtarma: her PTT iletiminin darboğaz kaydı (`PttTx`),
//! her ACK'in yolculuğu (`AckRec`: alıcının verdiği an, dönüş serileşmesinin başı, varış) ve
//! göndericinin izi (`Scenario::diag`, salt gözlem). Testler dosyanın sonunda.
//!
//! # [BUA] Ürün alıcısı, anahtarlı kayıp, darboğaz defteri (ölçüm aracı)
//!
//! Üç senaryo seçeneği; varsayılanları var olan bütün testleri bayt-aynı bırakır:
//!
//! * `Scenario::rx` — [`RxModel::Mirror`] (varsayılan): 0x14 alıcısının ACK kadansı + ölçüm aralığı
//!   ve `pair_rate` [`RxMirror`] kopyasından (melez; ACK bütçesi `ack_return_bw`'den).
//!   [`RxModel::Product`]: gerçek `Receiver` ürünün sunucu yuvası gibi kurulur (bütçe = dönüş
//!   hattı [`PROFILE_DOWN`], CAPS kolu: `set_ack_bitmap(true)`, `set_pair_squeeze_line(beyan ileri
//!   hat)`, `set_ack_bitmap_ptt_lean(ptt_lean)`); her ACK üretildiği anda kodlanır, mühürlü boyla
//!   ([`ACK_SEAL`]) dönüş hattında serileşir, varışta `AckFrame::decode_with_bitmap` ile çözülür ve
//!   göndericiye `client_core::runtime` ACK kolunun sırasıyla verilir: `observe_ack_feedback`
//!   (çerçevenin `seen_count`/`v2`'si), `note_ack_arrival_rate`, `note_ack_pair_rate`,
//!   `set_next_ack_evidence` (kanıt aralığı), `note_ack_forward_interval` (`span_first_full`,
//!   `rx_span` × 256 µs, M = teyitli ∩ [span_first, largest]), `Event::AckReceived`. Alıcıya her
//!   `on_datagram` / `on_ack_timer` çağrısından önce dönüş hattının o anki durumu verilir
//!   (`set_return_line_ahead_ns`, `set_uplink_yield`).
//! * `Scenario::loss` — [`LossModel::Lcg`] (varsayılan): sunulan datagram sırasına bağlı tek LCG.
//!   [`LossModel::Keyed`]: karar = `splitmix64(tohum, sınıf, kimlik, o öğenin kaçıncı iletimi)`
//!   binde değeri < `loss_permille` (ürün fikstürü `asym_product_outcome` anahtarlı kipiyle aynı
//!   karma; sınıf: veri birimi, kimlik birim; FEC paritesi, kimlik `blok << 16 | ESI`). Sıra
//!   göndericinin iletim kararında sayılır (kuyrukta düşen iletim de sayılır): iki kol farklı
//!   davransa da aynı mantıksal iletim aynı kaderi alır.
//! * `Scenario::ledger` — darboğaz defteri (salt gözlem): darboğaza giren tel baytı sınıf
//!   (emisyon nedeni: yeni DATA, ARQ, PTO probu, kopya [kaynağıyla], FEC paritesi) × yük (PTT,
//!   metin, dosya, FEC) başına, kuyrukta ve hatta düşen bayt, FIFO en büyük bekleme ve doluluk,
//!   gönderim tavanının izi (an, değer, ACK no), göndericide bekleyen veri (saniyede bir). Defter
//!   koşu sonunda hat modelinin sayaçlarıyla birebir sağlanır (`assert`; ölçüm aracının
//!   doğrulaması, kabul kapısı değil). Açıkken göndericinin emisyon izi her olaydan sonra
//!   boşaltılır (sınıf kaynağı).
//!
//! Rapor kolları: `bua_product_receiver_report` (yalnız sayı basar; aracın sağlaması dışında iddia
//! yok). Koşu: `cargo test --release -p adaptive-transport --test starved_line_sim
//! bua_product_receiver_report -- --nocapture`. Çıktı satırları makine okunurdur, alanlar
//! `anahtar=değer`: `BUA <kol> <alıcı> tohum=<n> ...` (özet), `BUA-B` / `BUA-D2` (var olan (b) ve
//! (d-2) testlerinin ölçüleri ve sınırları), `BUA-DEFTER` (sınıf × yük), `BUA-HAT` (sayaçlar),
//! `BUA-TAVAN` (tavan izi), `BUA-BİRİKİM` (gönderici). Alıcı adı `urun` | `ayna`.
//!
//! # [İZ-ÖZET] Karar dizisinin özeti (ölçüm aracı)
//!
//! Her koşu alıcının çıkardığı her ACK'i (çıkış anı, kodlanmış baytlar; dönüş hattına verildiği
//! yerde) ve göndericinin emisyon izini (`tests/iz_ozet`) katlar. İz yalnız TEK boşaltma noktasından
//! okunur: `Outcome::emit_log` (defter açıkken her olaydan sonra `TxCount::drain`, kapalıyken koşu
//! sonunda tek alım); ikinci bir alım yoktur. Kesilme denetimi pencere boyuyla (defter: en büyük
//! `drain` penceresi; defter kapalı: bütün koşu). `iz_ozet_is_deterministic_and_sensitive` matrisi
//! iki kez koşar ve defter açık / kapalı (iz açık) kolunun aynı özeti verdiğini sınar. Tanıklık:
//! [`RxModel::Mirror`] (0x14 + ölçüm aralığı / `pair_rate` [`RxMirror`] kopyasından) ve
//! [`RxModel::Product`] (gerçek 0x15 alıcısı, ürün ACK kolu); FEC yok; kayıp [`LossModel::Lcg`]
//! (sıralı) ya da [`LossModel::Keyed`] (mantıksal iletime anahtarlı); dönüşte kayıp yok. Alıcı
//! kuralı değişikliklerinin "özet aynı" kabulü yalnız Product kolunda anlamlıdır.

mod common;
mod iz_ozet;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use common::keyed::{keyed_permille, OrdinalBook, KEY_CLASS_FEC, KEY_CLASS_UNIT, SIDE_SIM};
use common::tohum;
use iz_ozet::IzOzet;

use adaptive_transport::ack::{
    AckFrame, ACK_BITMAP_MAX_BITS, ACK_DELAY_UNIT_US, PAIR_MIN_UDP_BYTES, PAIR_RATE_NONE,
    RX_SPAN_NONE,
};
use adaptive_transport::pacer::LineModel;
use adaptive_transport::receiver::{feedback_horizon_ns, Receiver, RxDatagram, RxKind};
use adaptive_transport::return_path::AckObservation;
use adaptive_transport::sender::{
    AckInfo, EmitCause, EmitDiag, Event, FeedbackStarvedRule, ForwardCopyLineScale,
    ForwardCopyRule, OpaqueUnit, RecoveredInfo, RecoveredUnit, Sender, SrLogicalRef, Timer,
    TransmitDecision, TransmitKind,
};

const MS: u64 = 1_000_000;
const SEC: u64 = 1_000_000_000;
const MTU: u64 = 1200;
const PROFILE_UP: u64 = 12_500;
const PROFILE_DOWN: u64 = 62;
const OVH: u64 = 28;
const ACK_SEAL: u64 = 22;
const ONE_WAY_NS: u64 = 300 * MS;
const FILE_UNIT: u64 = 1000;
const FILE_BASE_ID: u64 = 1_000_000;
const TEXT_ID: u64 = 500_000;
const VOICE_UNIT: u64 = 86;
/// Koordinatörün yazdığı paket içi yedekli PTT biçimi (#175, sahip 2026-11-22): 200 ms'de tek paket;
/// o anki demetle önceki iki demetin sesi (3 × 40 B) + tek başlık takımı (46 B) + demet başına
/// küçük etiket payı ≈ 172 B UDP gövdesi (≈ 200 B tel, ≈ 8 kbit/s). Hat koruması testleri bu yükle de
/// sınanır: kopya karışımına bağlı geçiş sağlam sayılmaz.
// Henüz hiçbir senaryo bu biçimi seçmiyor (yalnız `Scenario::voice_unit` belgesinde); clippy
// `-D warnings` kapısı için.
#[allow(dead_code)]
const PTT_PACKED_UNIT: u64 = 172;
const VOICE_PERIOD_NS: u64 = 200 * MS;
const VOICE_START_NS: u64 = 500 * MS;
/// Ürün kabul ölçütleri (`asym_product_outcome`): PTT demeti ve metin 1 s, dürüst dosya 14 s.
const PTT_BOUND_NS: u64 = SEC;
const TEXT_BOUND_NS: u64 = SEC;
const FILE_BOUND_NS: u64 = 14 * SEC;
/// Ürünün PTT kuralı (`client_core::runtime::PTT_FORWARD_COPIES` = 7,
/// `PTT_FORWARD_COPIES_MIN` = 6; aralık 200 ms / 7). 2026-11-16 kuralı: 5 iletim, 40 ms.
const PRODUCT_COPIES: u8 = 6;
const PRODUCT_MIN_COPIES: u8 = 5;
const PRODUCT_SPACING_NS: u64 = 200 * MS / 7;
const OLD_COPIES: u8 = 4;
const OLD_SPACING_NS: u64 = 40 * MS;

/// Ürün testinin dönüş-gecikmesi hücresinin çizelgesi (`asym_product_outcome`
/// `Cell::return_delay_varies`).
const REV_DELAY_PLAN: [(u64, u64); 8] = [
    (0, 300 * MS),
    (3 * SEC, 400 * MS),
    (6 * SEC, 500 * MS),
    (9 * SEC, 700 * MS),
    (12 * SEC, 500 * MS),
    (15 * SEC, 300 * MS),
    (18 * SEC, 700 * MS),
    (21 * SEC, 300 * MS),
];

#[derive(Debug, Clone)]
struct Scenario {
    /// İleri hattın hız çizelgesi: (başlangıç anı, B/s tel).
    fwd_plan: Vec<(u64, u64)>,
    /// Dönüş hattının tek yön gecikme çizelgesi: (başlangıç anı, ns).
    rev_delay_plan: Vec<(u64, u64)>,
    loss_permille: u64,
    queue_pkts: usize,
    /// Alıcıda bir datagramın bir sonrakinden sonra işlenme olasılığı (‰).
    reorder_permille: u64,
    /// Hedefli kayıp: bu birimin ilk `n` iletimi serileşmeden sonra düşer.
    targeted_drop: Option<(u64, u32)>,
    /// Dosya birimleri ve ilk sunum anı; `file_gap_ns > 0` ise birimler bu aralıkla tek tek
    /// sunulur (uygulamanın az göndermesi), 0 ise hepsi birden.
    file_units: u64,
    file_at_ns: u64,
    file_gap_ns: u64,
    voice_until_ns: u64,
    text_at_ns: Option<u64>,
    copies: u8,
    spacing_ns: u64,
    copy_scale_min: Option<u8>,
    /// PTT biriminin UDP gövde boyu (B). Bugünkü biçim [`VOICE_UNIT`] (40 B ses + 46 B başlık);
    /// paket içi yedekli biçim [`PTT_PACKED_UNIT`].
    voice_unit: u64,
    /// Alıcının ACK bütçesinin hesaplandığı dönüş hızı (B/s).
    ack_return_bw: u64,
    /// Ölçüm aralığı göndericiye verilir mi (`false` = karşı-olgu: eski cephe tahmincisi).
    interval: bool,
    /// Alıcının bu aralıkta (başlangıç, bitiş; ns, alıcıda ACK'in çıkış anı) çıkardığı ACK'ler ölçüm
    /// taşımaz (`rx_span` = yok): aralık kipinde ölçümsüz ACK dizisi.
    no_interval: Option<(u64, u64)>,
    /// Göndericinin emisyon / kayıp ilanı izi açılır (salt gözlem; karar okumaz).
    diag: bool,
    /// [PTT-YALIN] Kopya kuralı `copies`/`spacing_ns` ile OLDUĞU GİBİ kurulur (ürünün
    /// `ptt_forward_copy_rule(copies, spacing_ns)`: `below_id` = PTT şeridinin üstü, öncelik dosyanın
    /// altı; `copies == 0` = kopyasız öncelik kuralı). `false`: eski kurulum (`copies == 0` → 1 kopya,
    /// `below_id` 0).
    raw_copy_rule: bool,
    /// [PTT-YALIN] Bırakma: sunumundan bu kadar sonra teyitsiz PTT birimi motora
    /// `Event::RecoveredControl` (block_id 0, esi 0) ile bildirilir (ürünün son tarih yolu).
    ptt_deadline_ns: Option<u64>,
    /// `> 0`: `text_at_ns`'ten sonra bu aralıkla konuşma bitene dek ek metin birimleri
    /// (`TEXT_ID + k`). 0: tek metin birimi.
    text_period_ns: u64,
    /// [BUA] Alıcı modeli (modül belgesi).
    rx: RxModel,
    /// [BUA] İleri hattın rastgele kayıp kipi (modül belgesi).
    loss: LossModel,
    /// [BUA] Darboğaz defteri ve sağlaması (modül belgesi).
    ledger: bool,
    /// [İZ-ÖZET] Özet kayıtlı kipte kurulur (yalnız mutasyon sınaması).
    iz_kayit: bool,
    /// [ÖLÇÜM REJİMİ · G7] Alıcının çıkardığı bu sıradaki (0'dan) ACK dönüş hattını kullanır ve
    /// SONRA düşer (serileşme bedeli ödenir); `None` = dönüşte kayıp yok (bugünkü düzenek).
    rev_drop_ack: Option<usize>,
    /// [ÖLÇÜM REJİMİ · G7] Duruş yoklaması: gönderilmemiş birim varken ileri hatta en az
    /// [`STALL_MIN_NS`] hiç iletim yoksa aralık kaydedilir (salt okur).
    stall_probe: bool,
    seed: u64,
    t_max_ns: u64,
}

/// [BUA] Alıcı modeli.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RxModel {
    /// 0x14 alıcısı + [`RxMirror`] ölçüm kopyası (var olan testlerin düzeneği).
    Mirror,
    /// Ürünün bitmap alıcısı (0x15; `ptt_lean` = CAPS'te yalın PTT biti → 0x16). `return_bw` =
    /// alıcının ACK bütçesinin hesaplandığı dönüş hızı (B/s); ürün çalışma zamanında bu ucun
    /// yukarı yönü, yani [`PROFILE_DOWN`] ([`RxModel::PRODUCT`]). Başka değer yalnız ayrıştırma
    /// kolu içindir (aynanın bütçesiyle ürün alıcısı).
    Product { ptt_lean: bool, return_bw: u64 },
}

impl RxModel {
    /// Ürün çalışma zamanının kurulumu (0x15, bütçe dönüş hattından).
    const PRODUCT: Self = Self::Product {
        ptt_lean: false,
        return_bw: PROFILE_DOWN,
    };

    fn label(self) -> String {
        match self {
            Self::Mirror => "ayna".to_string(),
            Self::Product {
                ptt_lean,
                return_bw,
            } => {
                let mut l = "urun".to_string();
                if ptt_lean {
                    l.push_str("-yalin");
                }
                if return_bw != PROFILE_DOWN {
                    l.push_str(&format!("-bw{return_bw}"));
                }
                l
            }
        }
    }
}

/// [BUA] İleri hattın rastgele kayıp kipi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LossModel {
    /// Sunulan (serileşen) datagram sırasına bağlı tek LCG.
    Lcg,
    /// Mantıksal iletime anahtarlı karar (`common::keyed::keyed_permille`).
    Keyed,
}

// [BUA · ANAHTARLI-KAYIP] Sınıflar, karma ve sıra defteri tek kaynaktan (`common::keyed`; ürün
// fikstürü `asym_product_outcome` aynı dosyayı derler). Mühürleyen uç: düzenekte tek gönderici
// ([`SIDE_SIM`]).

/// [BUA · DEFTER] Darboğaza giren iletimin sınıfı (göndericinin emisyon nedeni).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TxClass {
    /// Birimin ilk iletimi.
    NewData,
    /// ARQ yeniden iletimi.
    Arq,
    /// PTO / kuyruk probu.
    PtoProbe,
    /// Zamanlanmış kopya ya da boş hat yeniden iletimi (kaynak kodu `DUP_SRC_*`).
    Copy(u64),
    /// Öncelikli şeridin kopyası (kaynak kodu).
    CopyPriority(u64),
    /// Kuruluş merdiveni kopyası (kaynak kodu).
    CopyEstablish(u64),
    /// FEC onarım sembolü.
    FecParity,
    /// İzde nedeni bulunmayan iletim (defter açıkken olmamalı; sağlama bunu da sınar).
    Unknown(&'static str),
}

impl TxClass {
    fn label(self) -> String {
        // Kaynak kodları `sender.rs` `DUP_SRC_*` (crate içi sabitler).
        let src = |c: u64| match c {
            1 => "kural",
            2 => "zamanlanmis",
            3 => "yakinsama-oncesi",
            4 => "kayip-kopya",
            5 => "ileri-kurtarma",
            6 => "ileriye-devir",
            7 => "kuyruk-canlilik",
            8 => "bos-hat",
            _ => "?",
        };
        match self {
            Self::NewData => "yeni".to_string(),
            Self::Arq => "arq".to_string(),
            Self::PtoProbe => "pto".to_string(),
            Self::Copy(c) => format!("kopya/{}", src(c)),
            Self::CopyPriority(c) => format!("kopya-oncelik/{}", src(c)),
            Self::CopyEstablish(c) => format!("kopya-kurulus/{}", src(c)),
            Self::FecParity => "fec".to_string(),
            Self::Unknown(k) => format!("bilinmiyor/{k}"),
        }
    }
}

/// [BUA · DEFTER] İletimin yükü.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Payload {
    Ptt,
    Text,
    File,
    Fec,
}

/// [BUA · DEFTER] Bir (sınıf, yük) hücresinin darboğaz sayaçları (tel baytı = UDP + 28).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ClassBytes {
    pkts: u64,
    bytes: u64,
    queue_drop_pkts: u64,
    queue_drop_bytes: u64,
    lost_pkts: u64,
    lost_bytes: u64,
}

/// [BUA] Bir iletimin darboğaza verilen meta verisi.
#[derive(Debug, Clone, Copy)]
struct TxMeta {
    key_class: u8,
    key_id: u64,
    class: TxClass,
    payload: Payload,
}

/// [BUA · DEFTER] Hat modelinin sayaçları (tel baytı).
#[derive(Debug, Clone, Copy, Default)]
struct LineCounters {
    /// Darboğaza sunulan.
    offered_bytes: u64,
    offered_pkts: u64,
    /// Kuyruk dolu: düştü.
    queue_drop_bytes: u64,
    /// Serileşti.
    serialized_bytes: u64,
    serialized_pkts: u64,
    /// Serileşti, hatta düştü (rastgele ya da hedefli kayıp).
    lost_bytes: u64,
    /// Serileşti ve yayılıma girdi.
    delivered_bytes: u64,
    /// FIFO en büyük doluluk (serileşen dahil; paket, bayt).
    max_occ_pkts: u64,
    max_occ_bytes: u64,
    /// En büyük kuyruk beklemesi (serileşme başlangıcı − sunum).
    max_wait_ns: u64,
}

impl Scenario {
    fn honest(seed: u64) -> Self {
        Self {
            fwd_plan: vec![(0, PROFILE_UP)],
            rev_delay_plan: vec![(0, ONE_WAY_NS)],
            loss_permille: 200,
            queue_pkts: 64,
            reorder_permille: 0,
            targeted_drop: None,
            file_units: 41,
            file_at_ns: 0,
            file_gap_ns: 0,
            voice_until_ns: 0,
            text_at_ns: None,
            copies: PRODUCT_COPIES,
            spacing_ns: PRODUCT_SPACING_NS,
            copy_scale_min: Some(PRODUCT_MIN_COPIES),
            voice_unit: VOICE_UNIT,
            ack_return_bw: PROFILE_DOWN,
            interval: true,
            no_interval: None,
            diag: false,
            raw_copy_rule: false,
            ptt_deadline_ns: None,
            text_period_ns: 0,
            rx: RxModel::Mirror,
            loss: LossModel::Lcg,
            ledger: false,
            iz_kayit: false,
            rev_drop_ack: None,
            stall_probe: false,
            seed,
            t_max_ns: 60 * SEC,
        }
    }
}

struct Bottleneck {
    plan: Vec<(u64, u64)>,
    queue_pkts: usize,
    loss_permille: u64,
    busy: VecDeque<u64>,
    wire: VecDeque<(u64, u64, u64, u64)>,
    lcg: u64,
    dropped_queue: Vec<u64>,
    waits: Vec<(u64, u64)>,
    targeted: Option<(u64, u32)>,
    tx_of_unit: HashMap<u64, u32>,
    /// PTT iletimleri (`unit_id < TEXT_ID`) darboğazda.
    ptt_log: Vec<PttTx>,
    /// Kuyruğa giren her iletimin serileşmesinin başladığı an (seq → ns).
    ser_start: HashMap<u64, u64>,
    /// Metin iletimleri (`TEXT_ID ≤ unit_id < FILE_BASE_ID`) darboğazda (kuyrukta düşenler dahil).
    text_log: Vec<PttTx>,
    /// [BUA] Kayıp kipi ve anahtarlı kipte (sınıf, kimlik) başına iletim sırası.
    mode: LossModel,
    seed: u64,
    ordinal: OrdinalBook,
    /// [BUA · DEFTER] `busy` ile aynı sırada: kuyruktaki iletimlerin tel baytı ve toplamı.
    busy_bytes: VecDeque<u64>,
    busy_bytes_sum: u64,
    /// [BUA · DEFTER] Sınıf × yük sayaçları ve hat sayaçları.
    book: BTreeMap<(TxClass, Payload), ClassBytes>,
    line: LineCounters,
}

/// Bir PTT iletiminin darboğazdaki kaydı.
#[derive(Debug, Clone, Copy)]
struct PttTx {
    /// Göndericinin iletimi verdiği an.
    at: u64,
    seq: u64,
    unit: u64,
    /// Serileşmenin bittiği an; kuyrukta düştüyse `None`.
    done: Option<u64>,
    /// Hatta düşmedi (alıcıya varır).
    delivered: bool,
}

impl Bottleneck {
    /// Senaryonun ileri hattı (kurulum `run`'dan taşındı; alanlar aynı).
    fn for_scenario(sc: &Scenario) -> Self {
        Self {
            plan: sc.fwd_plan.clone(),
            queue_pkts: sc.queue_pkts,
            loss_permille: sc.loss_permille,
            busy: VecDeque::new(),
            wire: VecDeque::new(),
            lcg: sc
                .seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407),
            dropped_queue: Vec::new(),
            waits: Vec::new(),
            targeted: sc.targeted_drop,
            tx_of_unit: HashMap::new(),
            ptt_log: Vec::new(),
            ser_start: HashMap::new(),
            text_log: Vec::new(),
            mode: sc.loss,
            seed: sc.seed,
            ordinal: OrdinalBook::default(),
            busy_bytes: VecDeque::new(),
            busy_bytes_sum: 0,
            book: BTreeMap::new(),
            line: LineCounters::default(),
        }
    }

    fn rate_at(&self, t: u64) -> u64 {
        self.plan
            .iter()
            .rev()
            .find(|&&(from, _)| from <= t)
            .map_or(self.plan[0].1, |&(_, r)| r)
    }

    fn rand_permille(&mut self) -> u64 {
        self.lcg = self
            .lcg
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.lcg >> 33) % 1000
    }

    fn book(&mut self, meta: TxMeta) -> &mut ClassBytes {
        self.book.entry((meta.class, meta.payload)).or_default()
    }

    fn send(&mut self, now: u64, seq: u64, udp: u64, unit_id: u64, meta: TxMeta) {
        let wire = udp + OVH;
        self.line.offered_bytes += wire;
        self.line.offered_pkts += 1;
        {
            let b = self.book(meta);
            b.pkts += 1;
            b.bytes += wire;
        }
        // [BUA · ANAHTARLI-KAYIP] Sıra iletim kararında sayılır (kuyrukta düşen de).
        let ordinal = match self.mode {
            LossModel::Lcg => 0,
            LossModel::Keyed => self.ordinal.next(meta.key_class, meta.key_id),
        };
        while self.busy.front().is_some_and(|&t| t <= now) {
            self.busy.pop_front();
            self.busy_bytes_sum -= self.busy_bytes.pop_front().unwrap_or(0);
        }
        if self.busy.len() >= self.queue_pkts {
            self.line.queue_drop_bytes += wire;
            {
                let b = self.book(meta);
                b.queue_drop_pkts += 1;
                b.queue_drop_bytes += wire;
            }
            self.dropped_queue.push(now);
            if unit_id < TEXT_ID {
                self.ptt_log.push(PttTx {
                    at: now,
                    seq,
                    unit: unit_id,
                    done: None,
                    delivered: false,
                });
            } else if unit_id < FILE_BASE_ID {
                self.text_log.push(PttTx {
                    at: now,
                    seq,
                    unit: unit_id,
                    done: None,
                    delivered: false,
                });
            }
            return;
        }
        let start = self.busy.back().copied().unwrap_or(now).max(now);
        let done = start + (udp + OVH) * SEC / self.rate_at(start);
        self.ser_start.insert(seq, start);
        self.busy.push_back(done);
        self.busy_bytes.push_back(wire);
        self.busy_bytes_sum += wire;
        self.line.max_occ_pkts = self.line.max_occ_pkts.max(self.busy.len() as u64);
        self.line.max_occ_bytes = self.line.max_occ_bytes.max(self.busy_bytes_sum);
        self.line.max_wait_ns = self.line.max_wait_ns.max(start - now);
        self.line.serialized_bytes += wire;
        self.line.serialized_pkts += 1;
        self.waits.push((now, start - now));
        let n = self.tx_of_unit.entry(unit_id).or_insert(0);
        *n += 1;
        let targeted = self.targeted.is_some_and(|(u, k)| u == unit_id && *n <= k);
        let lost = match self.mode {
            LossModel::Lcg => self.rand_permille() < self.loss_permille,
            LossModel::Keyed => {
                self.loss_permille > 0
                    && keyed_permille(self.seed, SIDE_SIM, meta.key_class, meta.key_id, ordinal)
                        < self.loss_permille
            }
        };
        let rec = PttTx {
            at: now,
            seq,
            unit: unit_id,
            done: Some(done),
            delivered: !(lost || targeted),
        };
        if unit_id < TEXT_ID {
            self.ptt_log.push(rec);
        } else if unit_id < FILE_BASE_ID {
            self.text_log.push(rec);
        }
        if lost || targeted {
            self.line.lost_bytes += wire;
            let b = self.book(meta);
            b.lost_pkts += 1;
            b.lost_bytes += wire;
            return;
        }
        self.line.delivered_bytes += wire;
        self.wire.push_back((done + ONE_WAY_NS, seq, unit_id, udp));
    }
}

#[derive(Default)]
struct TxCount {
    datagrams: u64,
    /// Verilen en büyük seq (bırakma anının sınırı).
    last_seq: u64,
    ptt_wire_bytes: u64,
    /// PTT iletimlerinin türü (seq → tür).
    ptt_kind: HashMap<u64, TransmitKind>,
    /// [BUA · DEFTER] Defter açık: göndericinin emisyon izi her olaydan sonra boşaltılır.
    ledger: bool,
    /// [BUA · DEFTER] Emisyon nedeni (seq → (neden, ref_seq)) ve izin tamamı (sırayla).
    causes: HashMap<u64, (EmitCause, u64)>,
    emit_all: Vec<EmitDiag>,
    /// [BUA · DEFTER] Darboğaza verilen bütün iletimlerin tel baytı (bağımsız sayaç) ve bunların
    /// `unit_id < TEXT_ID` olan FEC paritesi payı (`ptt_wire_bytes` onu da sayar).
    wire_bytes: u64,
    fec_low_bytes: u64,
    /// [BUA · ÜRÜN ALICISI] Verilen seq'ler (ürün çalışma zamanının PN → motor seq tablosu;
    /// düzenekte PN = seq).
    track_sent: bool,
    sent: BTreeSet<u64>,
    any_sent: bool,
    /// [İZ-ÖZET] `drain`'in gördüğü en büyük boşaltma penceresi (kesilme denetimi).
    emit_window_max: usize,
}

/// Emisyon nedeni olan iz kayıtları (kayıp ilanı, teyit, ACK çerçevesi değil).
fn is_emission(c: EmitCause) -> bool {
    matches!(
        c,
        EmitCause::Data
            | EmitCause::Retransmit
            | EmitCause::PtoProbe
            | EmitCause::Copy
            | EmitCause::CopyPriority
            | EmitCause::CopyEstablish
            | EmitCause::FecParity
    )
}

impl TxCount {
    /// [BUA · DEFTER] Göndericinin izini boşaltır (defter kapalıyken hiçbir şey yapmaz).
    fn drain(&mut self, s: &mut Sender) {
        if !self.ledger {
            return;
        }
        let log = s.take_diag_emit_log();
        self.emit_window_max = self.emit_window_max.max(log.len());
        for e in log {
            if is_emission(e.cause) {
                self.causes.insert(e.seq, (e.cause, e.ref_seq));
            }
            self.emit_all.push(e);
        }
    }

    /// [BUA] İletimin anahtarı, sınıfı ve yükü.
    fn meta(&self, d: &TransmitDecision) -> TxMeta {
        let payload = if d.kind == TransmitKind::FecParity {
            Payload::Fec
        } else if d.unit_id < TEXT_ID {
            Payload::Ptt
        } else if d.unit_id < FILE_BASE_ID {
            Payload::Text
        } else {
            Payload::File
        };
        let (key_class, key_id) = match d.send_record.map(|r| r.logical_ref) {
            Some(SrLogicalRef::Fec { block_id, esi }) if d.kind == TransmitKind::FecParity => {
                (KEY_CLASS_FEC, u64::from(block_id) << 16 | u64::from(esi))
            }
            _ => (KEY_CLASS_UNIT, d.unit_id),
        };
        let by_kind = |k: TransmitKind| match k {
            TransmitKind::Data => "data",
            TransmitKind::Retransmit => "retx",
            TransmitKind::Duplicate => "kopya",
            TransmitKind::FecParity => "fec",
            TransmitKind::CsProbe => "cs",
        };
        let class = match self.causes.get(&d.seq) {
            Some(&(EmitCause::Data, _)) => TxClass::NewData,
            Some(&(EmitCause::Retransmit, _)) => TxClass::Arq,
            Some(&(EmitCause::PtoProbe, _)) => TxClass::PtoProbe,
            Some(&(EmitCause::Copy, r)) => TxClass::Copy(r),
            Some(&(EmitCause::CopyPriority, r)) => TxClass::CopyPriority(r),
            Some(&(EmitCause::CopyEstablish, r)) => TxClass::CopyEstablish(r),
            Some(&(EmitCause::FecParity, _)) => TxClass::FecParity,
            _ if self.ledger => TxClass::Unknown(by_kind(d.kind)),
            _ => match d.kind {
                TransmitKind::Data => TxClass::NewData,
                TransmitKind::Retransmit => TxClass::Arq,
                TransmitKind::FecParity => TxClass::FecParity,
                _ => TxClass::Copy(0),
            },
        };
        TxMeta {
            key_class,
            key_id,
            class,
            payload,
        }
    }
}

struct ReturnLine {
    plan: Vec<(u64, u64)>,
    free_at: u64,
    last_arrival: u64,
    /// (varış, UDP yükü, ileti).
    wire: VecDeque<(u64, u64, RetMsg)>,
    /// Her ACK: (alıcının verdiği an, serileşmenin başladığı an).
    log: Vec<(u64, u64)>,
    /// [BUA] Çerçeve türü baytı → sayı; dönüş hattına verilen toplam tel baytı (UDP + 28).
    types: BTreeMap<u8, u64>,
    bytes: u64,
    /// [İZ-ÖZET] Alıcının çıkardığı ACK'ler (çıkış anı, kodlanmış baytlar) burada katlanır.
    iz: IzOzet,
    /// [ÖLÇÜM REJİMİ · G7] Düşecek ACK'in çıkış sırası, çıkan ACK sayısı, düşen ACK sayısı. Düşen
    /// ACK `log`'a yazılmaz (varış sırasıyla `log` hizası korunur).
    drop_ack: Option<usize>,
    emitted: usize,
    dropped: usize,
}

/// Dönüş hattında taşınan ACK.
enum RetMsg {
    /// [`RxModel::Mirror`]: 0x14 çerçevesinin çözülmüş hâli + `RxMirror` ölçümü.
    Mirror {
        arrival_rate: u16,
        ack: AckInfo,
        iv: IntervalMsg,
    },
    /// [`RxModel::Product`]: kodlanmış çerçeve; `measured = false` → `no_interval` aralığında
    /// çıktı (ölçüm göndericiye verilmez).
    Product { bytes: Vec<u8>, measured: bool },
}

/// Ölçüm aralığı (sözleşme §2) ve çift alt sınırı: (m_first, largest, rx_span, M, pair_rate).
type IntervalMsg = (u64, u64, Option<u64>, Vec<u64>, u16);

/// [İŞ-35 GECE HİZASI] Alıcının 0x15 alanlarının kuralı (`receiver.rs`, alıcı `482ef1e1` +
/// `df0630c3`), düzeneğin 0x14 alıcısının yanında aynı varışlarla üretilir:
/// * ölçüm aralığı `[span_first, largest]` (`Receiver::rx_span_field`): `span_first` = son çıkan
///   ACK'in en büyüğünden sonraki ilk alınan seq (bir ACK geriye; çıkan ACK yoksa bitmap tabanından,
///   `bitmap_base`: iki ACK öncesinin largest'ı + 1, `ACK_BITMAP_MAX_BITS` ile kırpılmış);
///   `rx_span = ilk_varış(largest) − ilk_varış(span_first)`, 256 µs'ye aşağı; `span_first ≥ largest`
///   ya da 0xFFFE birimi aşan süre → ölçüm yok (span_first = largest). M = alınan seq'lerin bu
///   aralıktakileri (ürün çalışma zamanı: çerçevenin teyit ettiği PN'ler `[span_first, largest]`);
/// * çift alt sınırı (`receiver::PairRate`): her varışta (kopya dahil) önceki varışa aralık `g` ve
///   bu datagramın UDP gövdesi `b`; `b ≥ PAIR_MIN_UDP_BYTES` ve `g ≥ 2 ms` ise `b / g`; alan son
///   ACK'ten bu yana en büyük İKİNCİ değer (yoksa `PAIR_RATE_NONE`), ACK'te sıfırlanır.
///   [SIKIŞMA · E · alıcı 4af53e94] Her varışta `g < 0,9 × (b + 28) / beyan_hat` ise çift sıkışmıştır:
///   o çift ve ARDINDAKİ çift sayılmaz (karar varış başına; `b`/`g` alt sınırlarından önce,
///   ACK'te sıfırlanmaz; `PairRate::squeezed`, `on_arrival`). Benzetimde beyan hat = [`PROFILE_UP`]
///   (ürünün sunucu yuvası `set_pair_squeeze_line(downlink_bps)`; düzenekte profil hep açık).
///
/// Alıcının 0x15 çerçevesinin kendisi (boyu, daralma alarmının erken ACK'i) bu kipte yoktur: ACK
/// kadansı 0x14 alıcısınındır (MELEZ). Gerçek 0x15 alıcısı [`RxModel::Product`] seçeneğindedir
/// (modül belgesi, [BUA]). (Gerçek alıcı bitmap kipinde bu düzenekte bir ara yeniden sıralamada
/// panik veriyordu: en büyüğü ilerlemeyen ACK'te `span_first` aralığı `largest + 1 ..= largest`;
/// `Receiver::rx_span_field` bugün o durumda ölçümsüz döner.)
#[derive(Default)]
struct RxMirror {
    first_arrival: HashMap<u64, u64>,
    received: std::collections::BTreeSet<u64>,
    /// Son iki çıkan ACK'in FARKLI largest'ı (alıcının `bitmap_emitted`; eşit largest yazılmaz).
    emitted: VecDeque<u64>,
    pair_prev: Option<u64>,
    pair_top: [u64; 2],
    /// [SIKIŞMA · E] Önceki varışın çifti sıkışmıştı (alıcının `PairRate::after_squeeze`).
    pair_after_squeeze: bool,
}

/// [SIKIŞMA · E] Sıkışma sınamasının payı (binde); `receiver.rs` `PAIR_SQUEEZE_PERMILLE` ile aynı
/// (orada crate içi sabit).
const PAIR_SQUEEZE_PERMILLE: u64 = 900;

/// [SIKIŞMA · E] Sıkışma sınamasının datagram zarfı (B, IPv4 + UDP); `receiver.rs`
/// `PAIR_SQUEEZE_OVERHEAD` ile aynı (orada crate içi sabit).
const PAIR_SQUEEZE_OVERHEAD: u64 = 28;

/// [SIKIŞMA · E] `receiver::PairRate::squeezed`: aralık `g` (ns) beyan hatta (`PROFILE_UP`, tel B/s)
/// `b + 28` baytın serileşmesinin binde 900'ünden kısa mı.
fn pair_squeezed(g: u64, b: u64) -> bool {
    u128::from(g) * 1_000 * u128::from(PROFILE_UP)
        < u128::from(PAIR_SQUEEZE_PERMILLE)
            * u128::from(b.saturating_add(PAIR_SQUEEZE_OVERHEAD))
            * u128::from(SEC)
}

impl RxMirror {
    fn on_arrival(&mut self, seq: u64, udp: u64, now: u64) {
        if let Some(p) = self.pair_prev {
            let g = now.saturating_sub(p);
            // [SIKIŞMA · E] Sıkışmış çift ve ardındaki çift sayılmaz.
            let squeezed = pair_squeezed(g, udp);
            let skip = squeezed || self.pair_after_squeeze;
            self.pair_after_squeeze = squeezed;
            if !skip && udp >= PAIR_MIN_UDP_BYTES && g >= 2 * MS {
                let r = udp * SEC / g;
                if r > self.pair_top[0] {
                    self.pair_top = [r, self.pair_top[0]];
                } else if r > self.pair_top[1] {
                    self.pair_top[1] = r;
                }
            }
        }
        self.pair_prev = Some(now);
        self.first_arrival.entry(seq).or_insert(now);
        self.received.insert(seq);
    }

    /// Alıcı `largest` en büyüklü bir ACK çıkardı: (span_first, largest, rx_span, M, pair_rate).
    fn on_ack(&mut self, largest: u64) -> (u64, u64, Option<u64>, Vec<u64>, u16) {
        let base = if self.emitted.len() >= 2 {
            self.emitted.front().map_or(0, |&l| l + 1)
        } else {
            0
        }
        .max(largest.saturating_sub(ACK_BITMAP_MAX_BITS));
        let anchor = self.emitted.back().map_or(base, |&l| l + 1).max(base);
        let first = (anchor <= largest)
            .then(|| self.received.range(anchor..=largest).next().copied())
            .flatten()
            .filter(|&f| f < largest);
        let span = first.and_then(|f| {
            let d = self.first_arrival[&largest].saturating_sub(self.first_arrival[&f]);
            let u = d / (ACK_DELAY_UNIT_US * 1000);
            (u < u64::from(RX_SPAN_NONE)).then_some(u * ACK_DELAY_UNIT_US * 1000)
        });
        let first = if span.is_some() {
            first.unwrap_or(largest)
        } else {
            largest
        };
        let m: Vec<u64> = self.received.range(first..=largest).copied().collect();
        let pair = if self.pair_top[1] == 0 {
            PAIR_RATE_NONE
        } else {
            u16::try_from(self.pair_top[1].min(u64::from(PAIR_RATE_NONE) - 1)).unwrap_or(0)
        };
        self.pair_top = [0, 0];
        // [S0b] Alıcının `note_bitmap_emitted` kuralı: eşit `largest` geçmişe yazılmaz. Bu aynanın
        // çıktısı kuraldan bağımsızdır (taban ≤ çapa = `back() + 1`, `back()` iki kuralda aynı);
        // ayna alıcının geçmişini birebir izlesin diye.
        if self.emitted.back() != Some(&largest) {
            if self.emitted.len() >= 2 {
                self.emitted.pop_front();
            }
            self.emitted.push_back(largest);
        }
        (first, largest, span, m, pair)
    }
}

impl ReturnLine {
    fn delay_at(&self, t: u64) -> u64 {
        self.plan
            .iter()
            .rev()
            .find(|&&(from, _)| from <= t)
            .map_or(self.plan[0].1, |&(_, d)| d)
    }

    fn send(&mut self, now: u64, udp: u64, frame_type: u8, msg: RetMsg) {
        let start = self.free_at.max(now);
        let index = self.emitted;
        self.emitted += 1;
        if self.drop_ack == Some(index) {
            // Hattı kullanır, sonra düşer.
            self.free_at = start + (udp + OVH) * SEC / PROFILE_DOWN;
            *self.types.entry(frame_type).or_insert(0) += 1;
            self.bytes += udp + OVH;
            self.dropped += 1;
            return;
        }
        self.log.push((now, start));
        self.free_at = start + (udp + OVH) * SEC / PROFILE_DOWN;
        let arrival = (self.free_at + self.delay_at(self.free_at)).max(self.last_arrival);
        self.last_arrival = arrival;
        *self.types.entry(frame_type).or_insert(0) += 1;
        self.bytes += udp + OVH;
        self.wire.push_back((arrival, udp, msg));
    }

    /// [BUA · ÜRÜN ALICISI] Alıcının ürettiği çerçeve o anda kodlanır ve mühürlü boyla hatta
    /// verilir (ürün çalışma zamanı ACK'i üretildiği yerde mühürleyip gönderir).
    fn send_product(&mut self, now: u64, frame: &AckFrame, measured: bool) {
        let bytes = frame.encode();
        self.iz.ack(now, &bytes);
        let udp = bytes.len() as u64 + ACK_SEAL;
        let t = bytes.first().copied().unwrap_or(0);
        self.send(now, udp, t, RetMsg::Product { bytes, measured });
    }
}

#[derive(Debug)]
struct Outcome {
    file_done_ns: Option<u64>,
    /// (gönderim anı, darboğaz beklemesi).
    waits: Vec<(u64, u64)>,
    drops_queue: usize,
    /// Kuyrukta düşmelerin anları (göndericinin hatta verdiği an).
    drop_times: Vec<u64>,
    /// Korumanın hız tahmininin değiştiği anlar: (an, tahmin).
    rate_trace: Vec<(u64, Option<u64>)>,
    guard: Option<(Option<u64>, u64)>,
    /// Demet başına (plan, sıralı teslim gecikmesi); teslim edilmeyen `None`.
    voice: Vec<(u64, Option<u64>)>,
    text_delay_ns: Option<u64>,
    ptt_wire_bytes: u64,
    acks_at: Vec<u64>,
    /// `acks_at` ile aynı sırada: ACK ölçüm aralığı taşıyor muydu.
    ack_measured: Vec<bool>,
    interval: Option<(u64, u64, Option<i64>)>,
    /// Gönderim tavanının değiştiği anlar: (an, tavan B/s).
    pace_trace: Vec<(u64, u64)>,
    /// PTT iletimleri (darboğaz kaydı + göndericinin verdiği tür).
    ptt_tx: Vec<(PttTx, TransmitKind)>,
    /// ACK'ler varış sırasıyla.
    acks: Vec<AckRec>,
    /// Demet başına ilk varış (alıcı); varmayan `None`.
    voice_first: Vec<Option<u64>>,
    /// Göndericinin izi (`Scenario::diag`).
    emit_log: Vec<EmitDiag>,
    /// ACK başına (varış, en büyük teyitli seq'in darboğazda serileşme başlangıcı, korunan hız,
    /// gönderim tavanı), varış sırasıyla.
    per_ack: Vec<(u64, u64, Option<u64>, u64)>,
    /// [PTT-YALIN] Bırakılan PTT birimleri: (birim, an, bırakmadan önce verilen en büyük seq).
    ptt_expired: Vec<(u64, u64, u64)>,
    /// Metin birimleri: (sunum, teslim gecikmesi).
    text_delays: Vec<(u64, Option<u64>)>,
    /// Metin iletimleri (darboğaz kaydı).
    text_tx: Vec<PttTx>,
    /// [BUA · DEFTER] Sınıf × yük sayaçları, hat sayaçları (defter kapalıyken de sayılır; sınıf
    /// yalnız defter açıkken emisyon nedenidir).
    book: BTreeMap<(TxClass, Payload), ClassBytes>,
    line: LineCounters,
    /// [BUA · DEFTER] Gönderim tavanının izi: (an, tavan B/s, göndericiye varan kaçıncı ACK).
    ceil_trace: Vec<(u64, u64, usize)>,
    /// [BUA · DEFTER] (an, gönderilmemiş birim, uçuştaki bayt), saniyede bir (defter açıkken).
    backlog: Vec<(u64, usize, u64)>,
    /// [BUA] Dönüş hattı: çerçeve türü → sayı, toplam tel baytı.
    ack_types: BTreeMap<u8, u64>,
    ack_wire_bytes: u64,
    /// [İZ-ÖZET] Karar dizisinin özeti (ACK'ler + `emit_log`).
    iz: IzOzet,
    /// [ÖLÇÜM REJİMİ · G7] Duruşlar ve dönüşte düşen ACK sayısı.
    stalls: Vec<Stall>,
    acks_dropped: usize,
}

/// [ÖLÇÜM REJİMİ · G7] Duruş içindeki bir olay (sınıfın dayanağı; `SLS-G7` satırına yazılır).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StallEvent {
    /// Göndericiye ACK vardı (koşudaki sırası, 1'den).
    Ack(usize),
    /// Koruma hızı (`diag_line_guard_pace`) değişti: yeni değer (B/s; koruma yoksa 0).
    Pace(u64),
}

/// [ÖLÇÜM REJİMİ · G7] Duruş başına kaydedilen olay sayısının tavanı (SR-AUDIT-001). Bir duruş
/// en çok bir iki ACK aralığı (5,4–8,6 s) sürer; ACK başına en çok bir hız değişimi olur — 16
/// olay bunun birkaç katıdır. Taşan olay sayılır (`events_dropped`), yazılmaz.
const STALL_EVENT_CAP: usize = 16;

/// [ÖLÇÜM REJİMİ · G7] Bir duruş. [S1a düzeltme 2] Sınıf duruşun TAMAMI üzerinden hesaplanır:
/// her tik (1 ms) güncel koruma hızıyla uçuş tavanının ALT sınırı
/// ([`flight_ceiling_lower_bound`]) yeniden hesaplanır ve `uçuş + MTU − alt sınır`'ın en büyüğü
/// ile ilk aşıldığı an tutulur. Gerekçe: tavan GÜNCEL hızın işlevidir (`sender.rs`
/// `cc_feedback_floor` ← `cc_feedback_cap` ← `LineGuard::pace_bps`); duruşun ortasında varan ve
/// hızı kesen bir ACK tavanı anında düşürür. Yalnız başlangıçta örneklemek (ilk sürüm) bu düşüşü
/// görmez: başlangıç, son iletimden 1 ms sonradır ve o iletim tavana sığdığı için neredeyse her
/// zaman `hayır` verirdi.
#[derive(Debug, Clone)]
struct Stall {
    from: u64,
    to: u64,
    /// Koşu sonunda hâlâ açıktı: bitiren iletim yok, `to` = koşunun son tiki.
    open: bool,
    /// Başlangıçta uçuştaki bayt ve tavanın alt sınırı (RTT örneği yoksa `None`).
    inflight: u64,
    ceiling_lo: Option<u64>,
    /// Duruş boyunca, alt sınırın bilindiği tiklerde `uçuş + MTU − alt sınır`'ın en büyüğü
    /// (hiç bilinmediyse `None`).
    max_excess: Option<i64>,
    /// En büyük aşımın anı, o andaki uçuş ve alt sınır.
    max_at: Option<(u64, u64, u64)>,
    /// İlk aşımın (> 0) anı, o andaki uçuş ve alt sınır.
    first_exceed: Option<(u64, u64, u64)>,
    /// Alt sınırın bilinmediği tik sayısı (RTT örneği yok).
    unknown_ticks: u64,
    /// Duruş içindeki ACK varışları ve hız değişimleri: (an, olay, o tikte olay işlendikten
    /// sonraki uçuş, tavan alt sınırı); en çok [`STALL_EVENT_CAP`].
    events: Vec<(u64, StallEvent, u64, Option<u64>)>,
    events_dropped: u64,
    /// Olay çıkarımı için son görülen ACK sayısı ve koruma hızı.
    acks_seen: usize,
    pace_seen: u64,
}

impl Stall {
    fn begin(now: u64, acks_seen: usize, pace_seen: u64) -> Self {
        Self {
            from: now,
            to: now,
            open: false,
            inflight: 0,
            ceiling_lo: None,
            max_excess: None,
            max_at: None,
            first_exceed: None,
            unknown_ticks: 0,
            events: Vec::new(),
            events_dropped: 0,
            acks_seen,
            pace_seen,
        }
    }

    fn len(&self) -> u64 {
        self.to - self.from
    }

    fn push_event(&mut self, ev: (u64, StallEvent, u64, Option<u64>)) {
        if self.events.len() < STALL_EVENT_CAP {
            self.events.push(ev);
        } else {
            self.events_dropped += 1;
        }
    }

    /// Bu tikteki ACK varışlarını ve hız değişimini olay olarak yazar (tikin olayları
    /// işlendikten sonraki uçuş ve tavan alt sınırıyla).
    fn note_events(
        &mut self,
        now: u64,
        acks: usize,
        pace: u64,
        inflight: u64,
        ceiling_lo: Option<u64>,
    ) {
        while self.acks_seen < acks {
            self.acks_seen += 1;
            let k = self.acks_seen;
            self.push_event((now, StallEvent::Ack(k), inflight, ceiling_lo));
        }
        if pace != self.pace_seen {
            self.pace_seen = pace;
            self.push_event((now, StallEvent::Pace(pace), inflight, ceiling_lo));
        }
    }

    /// Bu tikteki uçuş ve tavan alt sınırı (ilk çağrı başlangıç örneğidir).
    fn observe(&mut self, now: u64, inflight: u64, ceiling_lo: Option<u64>) {
        if now == self.from {
            self.inflight = inflight;
            self.ceiling_lo = ceiling_lo;
        }
        let Some(c) = ceiling_lo else {
            self.unknown_ticks += 1;
            return;
        };
        let excess = i64::try_from(inflight + MTU).unwrap_or(i64::MAX)
            - i64::try_from(c).unwrap_or(i64::MAX);
        if self.max_excess.is_none_or(|m| excess > m) {
            self.max_excess = Some(excess);
            self.max_at = Some((now, inflight, c));
        }
        if excess > 0 && self.first_exceed.is_none() {
            self.first_exceed = Some((now, inflight, c));
        }
    }

    /// Duruşun uçuş tavanıyla ilişkisi (duruşun TAMAMI üzerinden). `olası`: duruşun en az bir
    /// tikinde uçuş + bir MTU tavanın alt sınırını aştı — tavan duruşuyla tutarlıdır ama
    /// kanıtlanmadı (göndericinin rtprop'u ve dolayısıyla tam tavan testten gözlenemez; bu adım
    /// src'ye teşhis eklemez). `hayır`: alt sınır her tikte biliniyordu ve hiçbir tikte aşılmadı —
    /// en büyük datagram bile duruş boyunca tavana sığıyordu; duruşun nedeni tavan DEĞİL
    /// (alt sınır gerçekten alt sınır olduğu ölçüde). `belirsiz`: aşım yok ama alt sınırın
    /// bilinmediği tik var (RTT örneği yokken gönderici başlangıç RTT'siyle çalışır).
    fn ceiling_class(&self) -> &'static str {
        match self.max_excess {
            Some(e) if e > 0 => "olası",
            Some(_) if self.unknown_ticks == 0 => "hayır",
            _ => "belirsiz",
        }
    }

    /// `SLS-G7` satırının duruş alanları.
    fn detail(&self) -> String {
        let triple = |x: Option<(u64, u64, u64)>| {
            x.map_or("-".to_string(), |(at, f, c)| {
                format!("{}ms/{f}B/{c}B", at / MS)
            })
        };
        let events: Vec<String> = self
            .events
            .iter()
            .map(|&(at, e, f, c)| {
                let what = match e {
                    StallEvent::Ack(k) => format!("ack{k}"),
                    StallEvent::Pace(p) => format!("hız{p}"),
                };
                format!("{}:{what}@{f}B/{}B", at / MS, bua_opt(c))
            })
            .collect();
        format!(
            "acik={} bas_ucus_B={} bas_tavan_alt_B={} asim_max_B={} asim_max_an={} ilk_asim={} \
             bilinmeyen_tik={} olaylar=[{}] olay_tasan={}",
            if self.open { "evet" } else { "hayır" },
            self.inflight,
            bua_opt(self.ceiling_lo),
            self.max_excess.map_or("-".to_string(), |e| e.to_string()),
            triple(self.max_at),
            triple(self.first_exceed),
            self.unknown_ticks,
            events.join(","),
            self.events_dropped,
        )
    }
}

/// [ÖLÇÜM REJİMİ · G7] Şu anki uçuş tavanının alt sınırı (RTT örneği ya da ACK yoksa `None`).
fn ceiling_lo_now(s: &Sender, acks: &[AckRec], rev_delay_min_ns: u64) -> Option<u64> {
    let ack_udp_min = acks.iter().map(|a| a.udp).min()?;
    if s.diag_rtt_sample_count() == 0 {
        return None;
    }
    s.diag_line_guard_pace()
        .map(|(pace, _)| flight_ceiling_lower_bound(pace, rev_delay_min_ns, ack_udp_min))
}

/// [ÖLÇÜM REJİMİ · G7] `ack_delay` alanının çözünürlüğü (V2 0x14/0x15: 256 µs; `ack.rs`): RTT
/// örneği `ham − ack_delay` bu kadar küçük çıkabilir (alt sınırın emniyet payı).
const ACK_DELAY_QUANTUM_NS: u64 = 256_000;

/// [ÖLÇÜM REJİMİ · G7] Uçuş tavanının alt sınırı (B). Tavanın kendisi `sender.rs`
/// `cc_feedback_floor` / `cc_feedback_cap`: `hız_tavanı × (geri bildirim ufku + rtprop)`,
/// `hız_tavanı = pacing_cap × min(1, koruma_pace / profil_hattı)` (düzenek kurulumu [`sender`]).
/// rtprop testten gözlenemez; yerine fiziksel alt sınırı konur: ileri tek yön + en küçük dönüş
/// gecikmesi + şimdiye dek görülen en küçük ACK'in dönüş serileşmesi − [`ACK_DELAY_QUANTUM_NS`]
/// (örnek = varış − gönderim − ack_delay ≥ bu toplam). Sonuç tavanın ALTINDADIR; tavanın kopyası
/// değil, bir sınırdır (kopyanın sessiz ayrışması `hayır` sınıfını yalnız daraltır).
fn flight_ceiling_lower_bound(pace_bps: u64, rev_delay_min_ns: u64, ack_udp_min: u64) -> u64 {
    let cap = PROFILE_UP * MTU / (MTU + OVH);
    let cap_eff = if pace_bps < PROFILE_UP {
        (cap * pace_bps / PROFILE_UP).clamp(1, cap)
    } else {
        cap
    };
    let rtt_lo = (ONE_WAY_NS + rev_delay_min_ns + (ack_udp_min + OVH) * SEC / PROFILE_DOWN)
        .saturating_sub(ACK_DELAY_QUANTUM_NS);
    let horizon = u128::from(feedback_horizon_ns(PROFILE_DOWN) + rtt_lo);
    u64::try_from(u128::from(cap_eff) * horizon / u128::from(SEC)).unwrap_or(u64::MAX)
}

/// [ÖLÇÜM REJİMİ · G7] Duruş sayılan en kısa iletimsiz aralık: bir ACK aralığının (≥ 5,4 s) çok
/// altında, PTT periyodunun (200 ms) beş katı — PTT'nin bile çıkamadığı aralık.
const STALL_MIN_NS: u64 = SEC;
/// [ÖLÇÜM REJİMİ · G7] Duruş kaydının tavanı (SR-AUDIT-001).
const STALL_LOG_CAP: usize = 1_024;

/// [BUA · ÜRÜN ALICISI] `client_core::runtime` ACK kolunun göndericiye giden çağrıları, aynı
/// sırayla: `observe_ack_feedback` → `note_ack_arrival_rate` → (`note_ack_pair_rate`) →
/// `set_next_ack_evidence` → (`note_ack_forward_interval`) → [çağıran: `Event::AckReceived`].
/// Düzenekte PN = motor seq; çalışma zamanının PN → seq tablosu = verilen seq'ler (`tx.sent`).
/// `interval = false` karşı-olgu kolunun anahtarıdır (ürün çalışma zamanında yok): parantezli iki
/// çağrı yapılmaz. Döner: (ACK, en büyük teyitli seq, ACK ölçüm aralığı taşıyor mu).
fn product_ack_into_sender(
    s: &mut Sender,
    tx: &TxCount,
    interval: bool,
    bytes: &[u8],
    udp: u64,
    measured: bool,
    now: u64,
) -> (AckInfo, u64, bool) {
    let frame = AckFrame::decode_with_bitmap(bytes).expect("ürün ACK'i çözülür");
    s.observe_ack_feedback(
        AckObservation {
            wire_bytes: udp,
            seen_count: frame.seen_count,
            v2: frame.v2,
            sent_datagrams: tx.datagrams,
        },
        now,
    );
    s.note_ack_arrival_rate(frame.arrival_rate);
    if interval {
        if let Some(bm) = frame.bitmap.as_ref() {
            s.note_ack_pair_rate(bm.pair_rate);
        }
    }
    let expected = if tx.any_sent { tx.last_seq + 1 } else { 0 };
    let pns = frame.acked_full(expected);
    let in_table = |p: u64| tx.sent.contains(&p);
    let evidence = frame.evidence_span_full(expected);
    if let Some((lo, hi)) = evidence {
        let span = match (
            tx.sent.range(lo..=hi).next().copied(),
            tx.sent.range(lo..=hi).next_back().copied(),
        ) {
            (Some(a), Some(b)) => (a, b),
            _ => (1, 0),
        };
        s.set_next_ack_evidence(Some(span));
    }
    let mut has_span = false;
    if let (Some(bm), Some((lo, hi))) = (frame.bitmap.as_ref(), evidence) {
        let from = frame.span_first_full(expected).unwrap_or(lo).max(lo);
        let mut m: Vec<u64> = pns
            .iter()
            .copied()
            .filter(|&p| p >= from && p <= hi)
            .collect();
        m.sort_unstable();
        let first = m.first().copied().filter(|&p| in_table(p));
        let last = Some(hi).filter(|&p| in_table(p));
        if let (Some(first), Some(last)) = (first, last) {
            let received: Vec<u64> = m.iter().copied().filter(|&p| in_table(p)).collect();
            let span_ns = (bm.rx_span != RX_SPAN_NONE && measured)
                .then(|| u64::from(bm.rx_span) * ACK_DELAY_UNIT_US * 1000);
            has_span = span_ns.is_some();
            if interval {
                s.note_ack_forward_interval(first, last, span_ns, &received);
            }
        }
    }
    let largest = pns.iter().copied().max().unwrap_or(0);
    let acked_seqs = pns.into_iter().filter(|&p| in_table(p)).collect();
    (
        AckInfo {
            acked_seqs,
            ack_delay: frame.ack_delay_duration(),
        },
        largest,
        has_span,
    )
}

/// Bir ACK'in yolculuğu.
#[derive(Debug, Clone, Copy)]
struct AckRec {
    /// Alıcının ACK'i verdiği an.
    sent: u64,
    /// Dönüş hattında serileşmenin başladığı an.
    start: u64,
    /// Göndericiye varış.
    arrival: u64,
    /// UDP yükü (B).
    udp: u64,
    /// Çerçevenin teyit ettiği en büyük seq.
    largest: u64,
}

impl Outcome {
    fn min_rate(&self) -> Option<u64> {
        self.rate_trace.iter().filter_map(|&(_, r)| r).min()
    }

    fn rate_at_end(&self) -> Option<u64> {
        self.guard.and_then(|g| g.0)
    }

    fn voice_max_from(&self, t: u64) -> u64 {
        self.voice
            .iter()
            .filter(|&&(p, _)| p >= t)
            .map(|&(_, d)| d.unwrap_or(u64::MAX))
            .max()
            .unwrap_or(0)
    }

    /// Gönderim tavanının en küçüğü (ilk ACK'ten sonra; iz boşsa profil hattı).
    fn min_pace(&self) -> u64 {
        self.pace_trace
            .iter()
            .map(|&(_, p)| p)
            .min()
            .unwrap_or(PROFILE_UP)
    }

    /// Göndericiye üst üste gelen ölçümsüz ACK'lerin en uzun dizisi: (uzunluk, dizinin ikinci
    /// ACK'inin varışı, diziden sonraki ilk ölçülü ACK'in varışı).
    fn longest_unmeasured_run(&self) -> (usize, Option<u64>, Option<u64>) {
        let mut best = (0usize, None, None);
        let mut i = 0;
        while i < self.ack_measured.len() {
            if self.ack_measured[i] {
                i += 1;
                continue;
            }
            let start = i;
            while i < self.ack_measured.len() && !self.ack_measured[i] {
                i += 1;
            }
            if i - start > best.0 {
                best = (
                    i - start,
                    self.acks_at
                        .get(start + 1)
                        .copied()
                        .filter(|_| i - start >= 2),
                    self.acks_at.get(i).copied(),
                );
            }
        }
        best
    }

    fn drops_between(&self, from: u64, to: u64) -> usize {
        self.drop_times
            .iter()
            .filter(|&&t| t >= from && t < to)
            .count()
    }

    fn max_wait_between(&self, from: u64, to: u64) -> u64 {
        self.waits
            .iter()
            .filter(|&&(t, _)| t >= from && t < to)
            .map(|&(_, w)| w)
            .max()
            .unwrap_or(0)
    }
}

fn sender(sc: &Scenario) -> Sender {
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
    // `copies == 0`: kopya yok (paket içi yedekli biçim), öncelikli şerit kalır (`below_id` 0 →
    // hiçbir birim kopyalanmaz; kural yalnız öncelik için kurulur).
    s.set_forward_copy_rule(Some(if sc.raw_copy_rule {
        ForwardCopyRule {
            below_id: TEXT_ID,
            priority_below_id: FILE_BASE_ID,
            copies: sc.copies,
            spacing_ns: sc.spacing_ns,
        }
    } else {
        ForwardCopyRule {
            below_id: if sc.copies == 0 { 0 } else { TEXT_ID },
            priority_below_id: FILE_BASE_ID,
            copies: sc.copies.max(1),
            spacing_ns: sc.spacing_ns,
        }
    }));
    s.set_forward_copy_line_scale(sc.copy_scale_min.map(|m| ForwardCopyLineScale {
        declared_bps: PROFILE_UP,
        min_copies: m,
    }));
    s
}

#[allow(clippy::too_many_lines)]
fn run(sc: &Scenario) -> Outcome {
    let mut s = sender(sc);
    let mut r = Receiver::with_cc_port();
    match sc.rx {
        RxModel::Mirror => r.set_return_bandwidth(Some(sc.ack_return_bw)),
        // [BUA · ÜRÜN ALICISI] `client_core::runtime` sunucu yuvası: `PeerSlot::new` (kota R =
        // `RuntimeConfig::quota_r` varsayılanı 4, bütçe = bu ucun yukarı yönü = dönüş hattı),
        // `set_ack_rereport(cfg.ack_rereport)` (varsayılan kapalı), CAPS kolu (bitmap açık, sıkışma
        // sınaması eşin yukarı yönünün beyanıyla, yalın PTT biti). CAPS düzenekte ilk varıştan
        // önce işlenmiş sayılır.
        RxModel::Product {
            ptt_lean,
            return_bw,
        } => {
            r.set_quota_r(4);
            r.set_return_bandwidth(Some(return_bw));
            r.set_ack_rereport(false);
            r.set_ack_bitmap(true);
            r.set_pair_squeeze_line(Some(PROFILE_UP));
            r.set_ack_bitmap_ptt_lean(ptt_lean);
        }
    }
    let product_rx = matches!(sc.rx, RxModel::Product { .. });
    let mut fwd = Bottleneck::for_scenario(sc);
    s.set_diag_emit_log(sc.diag || sc.ledger);
    let mut reorder_lcg = sc.seed ^ 0x5A5A_5A5A;
    let mut ret = ReturnLine {
        plan: sc.rev_delay_plan.clone(),
        free_at: 0,
        last_arrival: 0,
        wire: VecDeque::new(),
        log: Vec::new(),
        types: BTreeMap::new(),
        bytes: 0,
        iz: if sc.iz_kayit {
            IzOzet::kayitli()
        } else {
            IzOzet::new()
        },
        drop_ack: sc.rev_drop_ack,
        emitted: 0,
        dropped: 0,
    };
    // [ÖLÇÜM REJİMİ · G7] Duruş yoklaması (salt okur: `unsent_units`, `inflight_bytes`,
    // `diag_line_guard_pace`, `diag_rtt_sample_count`).
    let mut stalls: Vec<Stall> = Vec::new();
    let mut stall_open: Option<Stall> = None;
    let rev_delay_min_ns = sc
        .rev_delay_plan
        .iter()
        .map(|&(_, d)| d)
        .min()
        .unwrap_or(ONE_WAY_NS);
    let mut stall_tx_seen = 0u64;
    let mut ack_log: Vec<AckRec> = Vec::new();
    let mut rx = RxMirror::default();
    let mut held: Option<(u64, u64, u64)> = None;
    let mut voice_offered: Vec<u64> = Vec::new();
    let mut voice_arrived: HashMap<u64, u64> = HashMap::new();
    let mut text_arrived: Option<u64> = None;
    let mut extra_text_offered: Vec<u64> = Vec::new();
    let mut extra_text_arrived: HashMap<u64, u64> = HashMap::new();
    let mut ptt_confirmed: HashSet<u64> = HashSet::new();
    let mut ptt_expired: Vec<(u64, u64, u64)> = Vec::new();
    let mut file_seen: HashSet<u64> = HashSet::new();
    let mut file_offered = 0u64;
    let mut file_done_ns = None;
    let mut tx = TxCount {
        ledger: sc.ledger,
        track_sent: product_rx,
        ..TxCount::default()
    };
    // [BUA · DEFTER] Tavan izi ACK numarasıyla (an, tavan, göndericiye varan kaçıncı ACK) ve
    // göndericide bekleyen veri (an, gönderilmemiş birim, uçuştaki bayt; saniyede bir).
    let mut ceil_trace: Vec<(u64, u64, usize)> = Vec::new();
    let mut backlog: Vec<(u64, usize, u64)> = Vec::new();
    let mut rx_bytes = 0u64;
    let mut rate_trace: Vec<(u64, Option<u64>)> = Vec::new();
    let mut acks_at = Vec::new();
    let mut pace_trace: Vec<(u64, u64)> = Vec::new();
    let mut ack_measured = Vec::new();
    let mut per_ack = Vec::new();
    let emit = |decs: Vec<TransmitDecision>,
                now: u64,
                fwd: &mut Bottleneck,
                tx: &mut TxCount,
                s: &mut Sender| {
        tx.drain(s);
        for d in decs {
            if d.kind == TransmitKind::CsProbe {
                continue;
            }
            tx.datagrams += 1;
            tx.last_seq = tx.last_seq.max(d.seq);
            if d.unit_id < TEXT_ID {
                tx.ptt_wire_bytes += d.size + OVH;
                tx.ptt_kind.insert(d.seq, d.kind);
                if d.kind == TransmitKind::FecParity {
                    tx.fec_low_bytes += d.size + OVH;
                }
            }
            if tx.track_sent {
                tx.sent.insert(d.seq);
            }
            tx.any_sent = true;
            tx.wire_bytes += d.size + OVH;
            let meta = tx.meta(&d);
            fwd.send(now, d.seq, d.size, d.unit_id, meta);
        }
    };
    let mut now = 0u64;
    while now < sc.t_max_ns {
        // Uygulama.
        let file_due = if sc.file_gap_ns == 0 {
            if now >= sc.file_at_ns {
                sc.file_units
            } else {
                0
            }
        } else if now >= sc.file_at_ns {
            ((now - sc.file_at_ns) / sc.file_gap_ns + 1).min(sc.file_units)
        } else {
            0
        };
        while file_offered < file_due {
            let decs = s.on_event(
                Event::AppData(OpaqueUnit {
                    id: FILE_BASE_ID + file_offered,
                    size: FILE_UNIT,
                }),
                now,
            );
            file_offered += 1;
            emit(decs, now, &mut fwd, &mut tx, &mut s);
        }
        let next_voice = voice_offered.len() as u64;
        let voice_at = VOICE_START_NS + next_voice * VOICE_PERIOD_NS;
        if voice_at < sc.voice_until_ns && now >= voice_at {
            voice_offered.push(voice_at);
            let decs = s.on_event(
                Event::AppData(OpaqueUnit {
                    id: next_voice,
                    size: sc.voice_unit,
                }),
                now,
            );
            emit(decs, now, &mut fwd, &mut tx, &mut s);
        }
        if sc.text_at_ns == Some(now) {
            let decs = s.on_event(
                Event::AppData(OpaqueUnit {
                    id: TEXT_ID,
                    size: 80,
                }),
                now,
            );
            emit(decs, now, &mut fwd, &mut tx, &mut s);
        }
        if let Some(t0) = sc.text_at_ns.filter(|_| sc.text_period_ns > 0) {
            let at = t0 + (extra_text_offered.len() as u64 + 1) * sc.text_period_ns;
            if at < sc.voice_until_ns && now >= at {
                let id = TEXT_ID + 1 + extra_text_offered.len() as u64;
                extra_text_offered.push(at);
                let decs = s.on_event(Event::AppData(OpaqueUnit { id, size: 80 }), now);
                emit(decs, now, &mut fwd, &mut tx, &mut s);
            }
        }
        let decs = s.on_event(Event::TimerFired(Timer::Pto), now);
        emit(decs, now, &mut fwd, &mut tx, &mut s);
        // [PTT-YALIN] Ürünün son tarih yolu (`runtime`, pace tick'te Pto'dan sonra): teyitsiz ve
        // sunumundan `deadline` geçmiş PTT birimleri motora teyitli bildirilir.
        if let Some(deadline) = sc.ptt_deadline_ns {
            ptt_confirmed.extend(
                s.take_confirmed_units()
                    .into_iter()
                    .filter(|&u| u < TEXT_ID),
            );
            let due: Vec<u64> = voice_offered
                .iter()
                .enumerate()
                .map(|(k, &at)| (k as u64, at))
                .filter(|&(k, at)| {
                    now.saturating_sub(at) >= deadline
                        && !ptt_confirmed.contains(&k)
                        && !ptt_expired.iter().any(|&(u, _, _)| u == k)
                })
                .map(|(k, _)| k)
                .collect();
            if !due.is_empty() {
                for &u in &due {
                    ptt_expired.push((u, now, tx.last_seq));
                }
                let decs = s.on_event(
                    Event::RecoveredControl(RecoveredInfo {
                        units: due
                            .iter()
                            .map(|&unit_id| RecoveredUnit {
                                unit_id,
                                block_id: 0,
                                esi: 0,
                            })
                            .collect(),
                    }),
                    now,
                );
                emit(decs, now, &mut fwd, &mut tx, &mut s);
            }
        }
        if now.is_multiple_of(200 * MS) {
            let decs = s.on_event(Event::TimerFired(Timer::RtpropProbe), now);
            emit(decs, now, &mut fwd, &mut tx, &mut s);
        }
        // Alıcı.
        if !product_rx {
            r.set_uplink_yield(ret.free_at > now);
        }
        let mut arrived = Vec::new();
        while fwd.wire.front().is_some_and(|&(t, _, _, _)| t <= now) {
            let (_, seq, uid, udp) = fwd.wire.pop_front().expect("var");
            arrived.push((seq, uid, udp));
        }
        let mut deliver = Vec::new();
        for a in arrived {
            if let Some(h) = held.take() {
                deliver.push(a);
                deliver.push(h);
                continue;
            }
            reorder_lcg = reorder_lcg
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            if (reorder_lcg >> 33) % 1000 < sc.reorder_permille {
                held = Some(a);
            } else {
                deliver.push(a);
            }
        }
        // [BUA] `no_interval` aralığında çıkan ACK'in ölçümü göndericiye verilmez.
        let measured_now = !sc.no_interval.is_some_and(|(a, b)| now >= a && now < b);
        let mut acks = Vec::new();
        for (seq, uid, udp) in deliver {
            rx_bytes += udp + OVH;
            if product_rx {
                // [BUA · ÜRÜN ALICISI] Çalışma zamanı her `on_datagram`'dan önce yukarı yön
                // hattının durumunu verir.
                r.set_return_line_ahead_ns(ret.free_at.saturating_sub(now));
                r.set_uplink_yield(ret.free_at > now);
            } else {
                rx.on_arrival(seq, udp, now);
            }
            r.set_next_datagram_bytes(udp);
            let out = r.on_datagram(
                RxDatagram {
                    seq,
                    unit_id: uid,
                    kind: RxKind::Data,
                },
                now,
            );
            for u in out.delivered {
                if u >= FILE_BASE_ID {
                    file_seen.insert(u);
                    if file_seen.len() as u64 == sc.file_units && file_done_ns.is_none() {
                        file_done_ns = Some(now);
                    }
                } else if u == TEXT_ID {
                    text_arrived.get_or_insert(now);
                } else if u > TEXT_ID {
                    extra_text_arrived.entry(u).or_insert(now);
                } else {
                    voice_arrived.entry(u).or_insert(now);
                }
            }
            if product_rx {
                if let Some(f) = out.ack {
                    ret.send_product(now, &f, measured_now);
                }
            } else {
                acks.extend(
                    out.ack
                        .map(|f| (f, rx.on_ack(r.largest_seq().unwrap_or(0)))),
                );
            }
        }
        if product_rx {
            r.set_return_line_ahead_ns(ret.free_at.saturating_sub(now));
            r.set_uplink_yield(ret.free_at > now);
            if let Some(f) = r.on_ack_timer(now) {
                ret.send_product(now, &f, measured_now);
            }
        } else {
            acks.extend(
                r.on_ack_timer(now)
                    .map(|f| (f, rx.on_ack(r.largest_seq().unwrap_or(0)))),
            );
        }
        for (frame, (m_first, largest, rx_span, m, pair_rate)) in acks {
            let expected = largest + 1;
            let bytes = frame.encode();
            ret.iz.ack(now, &bytes);
            let udp = bytes.len() as u64 + ACK_SEAL;
            // Ölçüm aralığı ve çift alt sınırı alıcının kuralıyla (`RxMirror`).
            let rx_span = rx_span.filter(|_| measured_now);
            ret.send(
                now,
                udp,
                bytes.first().copied().unwrap_or(0),
                RetMsg::Mirror {
                    arrival_rate: frame.arrival_rate,
                    ack: AckInfo {
                        acked_seqs: frame.acked_full(expected),
                        ack_delay: frame.ack_delay_duration(),
                    },
                    iv: (m_first, largest, rx_span, m, pair_rate),
                },
            );
        }
        while ret.wire.front().is_some_and(|&(t, _, _)| t <= now) {
            let (_, udp, msg) = ret.wire.pop_front().expect("var");
            let (sent, start) = ret.log[ack_log.len()];
            let ack = match msg {
                RetMsg::Mirror {
                    arrival_rate,
                    ack,
                    iv: (first, last, rx_span, m, pair_rate),
                } => {
                    ack_log.push(AckRec {
                        sent,
                        start,
                        arrival: now,
                        udp,
                        largest: ack.acked_seqs.iter().copied().max().unwrap_or(0),
                    });
                    acks_at.push(now);
                    ack_measured.push(rx_span.is_some());
                    s.observe_ack_feedback(
                        AckObservation {
                            wire_bytes: udp,
                            seen_count: 0,
                            v2: true,
                            sent_datagrams: tx.datagrams,
                        },
                        now,
                    );
                    s.note_ack_arrival_rate(arrival_rate);
                    // Ürün çalışma zamanının sırası: `pair_rate`, ölçüm aralığı, sonra ACK.
                    if sc.interval {
                        s.note_ack_pair_rate(pair_rate);
                        s.note_ack_forward_interval(first, last, rx_span, &m);
                    }
                    ack
                }
                RetMsg::Product { bytes, measured } => {
                    let (ack, largest, has_span) = product_ack_into_sender(
                        &mut s,
                        &tx,
                        sc.interval,
                        &bytes,
                        udp,
                        measured,
                        now,
                    );
                    ack_log.push(AckRec {
                        sent,
                        start,
                        arrival: now,
                        udp,
                        largest,
                    });
                    acks_at.push(now);
                    ack_measured.push(has_span);
                    ack
                }
            };
            let decs = s.on_event(Event::AckReceived(ack), now);
            emit(decs, now, &mut fwd, &mut tx, &mut s);
            let g = s.diag_line_guard().and_then(|g| g.0);
            if rate_trace.last().map(|&(_, r)| r) != Some(g) {
                rate_trace.push((now, g));
            }
            let p = s.diag_line_guard_pace().map_or(0, |p| p.0);
            if pace_trace.last().map(|&(_, q)| q) != Some(p) {
                pace_trace.push((now, p));
                ceil_trace.push((now, p, acks_at.len()));
            }
            let largest = ack_log.last().map_or(0, |a| a.largest);
            let ser = fwd.ser_start.get(&largest).copied().unwrap_or(0);
            per_ack.push((now, ser, g, p));
        }
        if sc.ledger && now.is_multiple_of(SEC) {
            backlog.push((now, s.unsent_units(), s.inflight_bytes()));
        }
        if sc.stall_probe {
            // [S1a düzeltme 2] Açık duruş her tik güncellenir: önce bu tikin ACK varışları ve hız
            // değişimi olay olarak yazılır; iletim olduysa duruş kapanır, olmadıysa güncel uçuş
            // ve güncel hızla tavanın alt sınırı yeniden örneklenir.
            let pace_now = s.diag_line_guard_pace().map_or(0, |p| p.0);
            if let Some(st) = stall_open.as_mut() {
                let lo = ceiling_lo_now(&s, &ack_log, rev_delay_min_ns);
                st.note_events(now, acks_at.len(), pace_now, s.inflight_bytes(), lo);
            }
            if tx.datagrams > stall_tx_seen {
                stall_tx_seen = tx.datagrams;
                if let Some(mut st) = stall_open.take() {
                    st.to = now;
                    if st.len() >= STALL_MIN_NS && stalls.len() < STALL_LOG_CAP {
                        stalls.push(st);
                    }
                }
            } else {
                if stall_open.is_none() && s.unsent_units() > 0 {
                    stall_open = Some(Stall::begin(now, acks_at.len(), pace_now));
                }
                if let Some(st) = stall_open.as_mut() {
                    st.observe(
                        now,
                        s.inflight_bytes(),
                        ceiling_lo_now(&s, &ack_log, rev_delay_min_ns),
                    );
                }
            }
        }
        let voice_left = (0..voice_offered.len() as u64).any(|v| {
            !voice_arrived.contains_key(&v) && !ptt_expired.iter().any(|&(u, _, _)| u == v)
        });
        let text_left = (sc.text_at_ns.is_some_and(|t| now >= t) && text_arrived.is_none())
            || extra_text_arrived.len() < extra_text_offered.len();
        let file_left = file_done_ns.is_none() && sc.file_units > 0;
        if now >= sc.voice_until_ns && !voice_left && !text_left && !file_left {
            break;
        }
        now += MS;
    }
    // [S1a düzeltme 2] Koşu sonunda açık kalan duruş da kaydedilir (bitiş = son işlenen tik,
    // `open`): yoksa sona dek süren duruş (kalıcı tıkanma, kuyruk-sonu) hiç ya da kısa görünürdü.
    if let Some(mut st) = stall_open.take() {
        st.to = now.min(sc.t_max_ns.saturating_sub(MS)).max(st.from);
        st.open = true;
        if st.len() >= STALL_MIN_NS && stalls.len() < STALL_LOG_CAP {
            stalls.push(st);
        }
    }
    // Sıralı teslim: demet k, 0..=k'nin hepsi geldiğinde çalınır.
    let mut played_at = 0u64;
    let mut voice = Vec::new();
    let mut gap = false;
    for (k, &planned) in voice_offered.iter().enumerate() {
        match voice_arrived.get(&(k as u64)) {
            Some(&t) if !gap => {
                played_at = played_at.max(t);
                voice.push((planned, Some(played_at - planned)));
            }
            _ => {
                gap = true;
                voice.push((planned, None));
            }
        }
    }
    let ptt_tx = fwd
        .ptt_log
        .iter()
        .map(|&p| (p, tx.ptt_kind[&p.seq]))
        .collect();
    let voice_first = (0..voice_offered.len() as u64)
        .map(|v| voice_arrived.get(&v).copied())
        .collect();
    let emit_log = if sc.ledger {
        tx.drain(&mut s);
        std::mem::take(&mut tx.emit_all)
    } else {
        s.take_diag_emit_log()
    };
    if sc.ledger {
        ledger_check(&fwd, &tx, rx_bytes, held.map_or(0, |h| h.2 + OVH));
    }
    // [İZ-ÖZET] İz tek boşaltma noktasından (`emit_log`) katlanır; pencere = defterin en büyük
    // `drain` penceresi ya da (defter kapalı) koşu sonundaki tek alım.
    let mut iz = std::mem::take(&mut ret.iz);
    if sc.ledger {
        iz.pencere_gozle(tx.emit_window_max);
        for e in &emit_log {
            iz.emit(e);
        }
    } else {
        iz.emit_penceresi(&emit_log);
    }
    Outcome {
        file_done_ns,
        waits: fwd.waits.clone(),
        drops_queue: fwd.dropped_queue.len(),
        drop_times: fwd.dropped_queue.clone(),
        rate_trace,
        guard: s.diag_line_guard(),
        voice,
        text_delay_ns: sc.text_at_ns.zip(text_arrived).map(|(a, b)| b - a),
        ptt_wire_bytes: tx.ptt_wire_bytes,
        acks_at,
        ack_measured,
        interval: s.diag_line_guard_interval(),
        pace_trace,
        ptt_tx,
        acks: ack_log,
        voice_first,
        emit_log,
        per_ack,
        ptt_expired,
        text_tx: fwd.text_log.clone(),
        text_delays: sc
            .text_at_ns
            .map(|t| (t, text_arrived.map(|a| a - t)))
            .into_iter()
            .chain(extra_text_offered.iter().enumerate().map(|(k, &at)| {
                (
                    at,
                    extra_text_arrived
                        .get(&(TEXT_ID + 1 + k as u64))
                        .map(|&a| a - at),
                )
            }))
            .collect(),
        book: fwd.book.clone(),
        line: fwd.line,
        ceil_trace,
        backlog,
        ack_types: ret.types.clone(),
        ack_wire_bytes: ret.bytes,
        iz,
        stalls,
        acks_dropped: ret.dropped,
    }
}

/// [BUA · DEFTER] Defterin hat modeliyle sağlaması (ölçüm aracının doğrulaması, kabul kapısı
/// değil): sınıf toplamları hat sayaçlarına, hat sayaçları birbirine ve alıcıya varan bayta eşit;
/// her iletimin nedeni izde bulundu.
fn ledger_check(fwd: &Bottleneck, tx: &TxCount, rx_bytes: u64, held_bytes: u64) {
    let sum = |f: fn(&ClassBytes) -> u64| fwd.book.values().map(f).sum::<u64>();
    let l = fwd.line;
    assert_eq!(sum(|b| b.bytes), l.offered_bytes, "defter: giren bayt");
    assert_eq!(sum(|b| b.pkts), l.offered_pkts, "defter: giren paket");
    assert_eq!(
        l.offered_bytes, tx.wire_bytes,
        "defter: gönderici ↔ darboğaz"
    );
    assert_eq!(l.offered_pkts, tx.datagrams, "defter: gönderici paket");
    assert_eq!(
        sum(|b| b.queue_drop_bytes),
        l.queue_drop_bytes,
        "defter: kuyrukta düşen"
    );
    assert_eq!(
        sum(|b| b.queue_drop_pkts),
        fwd.dropped_queue.len() as u64,
        "defter: kuyrukta düşen paket"
    );
    assert_eq!(sum(|b| b.lost_bytes), l.lost_bytes, "defter: hatta düşen");
    assert_eq!(
        l.offered_bytes,
        l.serialized_bytes + l.queue_drop_bytes,
        "hat: sunulan = serileşen + kuyrukta düşen"
    );
    assert_eq!(
        l.serialized_pkts,
        fwd.waits.len() as u64,
        "hat: serileşen paket"
    );
    assert_eq!(
        l.serialized_bytes,
        l.lost_bytes + l.delivered_bytes,
        "hat: serileşen = düşen + yayılan"
    );
    let on_wire: u64 = fwd.wire.iter().map(|w| w.3 + OVH).sum();
    assert_eq!(
        l.delivered_bytes,
        rx_bytes + on_wire + held_bytes,
        "hat: yayılan = alıcıya varan + yolda + sıra bekleyen"
    );
    let ptt: u64 = fwd
        .book
        .iter()
        .filter(|((_, p), _)| *p == Payload::Ptt)
        .map(|(_, b)| b.bytes)
        .sum();
    assert_eq!(
        ptt + tx.fec_low_bytes,
        tx.ptt_wire_bytes,
        "defter: PTT baytı"
    );
    let max_wait = fwd.waits.iter().map(|&(_, w)| w).max().unwrap_or(0);
    assert_eq!(l.max_wait_ns, max_wait, "hat: en büyük bekleme");
    assert!(
        l.max_occ_pkts <= fwd.queue_pkts as u64,
        "hat: doluluk FIFO tavanını aştı"
    );
    let unknown: Vec<_> = fwd
        .book
        .keys()
        .filter(|(c, _)| matches!(c, TxClass::Unknown(_)))
        .collect();
    assert!(
        unknown.is_empty(),
        "defter: nedeni izde olmayan iletim {unknown:?}"
    );
}

fn secs(ns: u64) -> String {
    if ns == u64::MAX {
        return "YOK".to_string();
    }
    format!("{:.2} s", ns as f64 / SEC as f64)
}

fn report(tag: &str, sc: &Scenario, o: &Outcome) {
    println!(
        "SİM {tag} tohum {} aralık={} dosya={} kuyruk_max={} kuyruk_düşen={} hız_izi={:?} \
         koruma={:?} ptt_max={} metin={} ptt_tel={} B ack={}",
        sc.seed,
        sc.interval,
        o.file_done_ns.map_or("YOK".to_string(), secs),
        secs(o.waits.iter().map(|&(_, w)| w).max().unwrap_or(0)),
        o.drops_queue,
        o.rate_trace
            .iter()
            .map(|&(t, r)| format!(
                "{}:{}",
                secs(t),
                r.map_or("-".to_string(), |r| r.to_string())
            ))
            .collect::<Vec<_>>(),
        o.guard,
        secs(o.voice_max_from(0)),
        o.text_delay_ns.map_or("-".to_string(), secs),
        o.ptt_wire_bytes,
        o.acks_at.len(),
    );
}

/// Korumanın hiç aşağı yönlü örnek almadığı (ya da beyanın %5'inden fazla indirmediği) koşu.
fn never_cut(o: &Outcome) -> bool {
    o.min_rate().is_none_or(|m| m * 20 >= PROFILE_UP * 19)
}

/// (a) İleri hat sabit (dürüst 12 500), yalnız dönüş gecikmesi artıyor (ürün hücresinin çizelgesi),
/// ACK'ler sık (bitmap kolu), dosya erken biter ve gönderici sonra yalnız PTT gönderir (tavanın
/// altında): kapasite düşürülmez.
///
/// Karşı-olgu (aynı koşu, ölçüm aralığı verilmeden: eski cephe tahmincisi): en az bir tohumda hat
/// beyanın %5'inden fazla düşürülür. Bu kol senaryonun kusuru gerçekten ürettiğini gösterir.
#[test]
fn a_return_delay_rise_does_not_cut_an_honest_line() {
    let mut control_cut = false;
    // [ÖLÇÜM REJİMİ] Tohum başı gövde; döner: karşı-olgu kesti mi.
    let body = |seed: u64| -> bool {
        let sc = Scenario {
            rev_delay_plan: REV_DELAY_PLAN.to_vec(),
            voice_until_ns: 25 * SEC,
            ack_return_bw: 4 * PROFILE_DOWN,
            ..Scenario::honest(seed)
        };
        let o = run(&sc);
        report("a/aday", &sc, &o);
        assert!(
            never_cut(&o),
            "tohum {seed}: dürüst hat düşürüldü: {:?}",
            o.rate_trace
        );
        let control = Scenario {
            interval: false,
            ..sc
        };
        let oc = run(&control);
        report("a/karşı-olgu", &control, &oc);
        !never_cut(&oc)
    };
    // [ÖLÇÜM REJİMİ] `KAMA_SLS_SEEDS` ek tohumları: assert'siz rapor (karşı-olgu kümesine girmez);
    // varsayılan tohumlardan ÖNCE koşar (varsayılan tohumun paniği ek tohumları kesmesin).
    for seed in tohum::extra_seeds("KAMA_SLS_SEEDS", 1..=3) {
        tohum::report_seed("sls/a", seed, || {
            body(seed);
        });
    }
    for seed in 1..=3u64 {
        control_cut |= body(seed);
    }
    assert!(
        control_cut,
        "karşı-olgu: eski tahminci bu senaryoda kesmedi"
    );
}

/// Bir koşunun ölçülen hatta yakınsadığı ilk an: tahmin `real`'in %10 içine girdiği an.
fn converged_at(o: &Outcome, real: u64) -> Option<u64> {
    o.rate_trace
        .iter()
        .find(|&&(_, r)| r.is_some_and(|r| r * 10 <= real * 11 && r * 10 >= real * 9))
        .map(|&(t, _)| t)
}

const DROP_AT_NS: u64 = 8 * SEC;
const DROP_TO: u64 = 6_250;
/// Düşüşten hemen sonra sunulan metin birimi (b).
const DROP_TEXT_AT_NS: u64 = 8_400 * MS;

fn drop_scenario(seed: u64, interval: bool) -> Scenario {
    Scenario {
        fwd_plan: vec![(0, PROFILE_UP), (DROP_AT_NS, DROP_TO)],
        file_units: 150,
        voice_until_ns: 40 * SEC,
        ack_return_bw: 4 * PROFILE_DOWN,
        interval,
        ..Scenario::honest(seed)
    }
}

/// (b) Gerçek ileri kapasite 8 s'de 12 500'den 6 250'ye düşüyor (gönderici dosyayla tavanda):
/// daralma algılanır ve hat ölçülen hızda kalır.
///
/// Sınırlar (varsayımlarla): ACK aralığı `T_ack` = düşüşten önceki en büyük ACK aralığı
/// (göndericide; alıcının ACK kadansı, bu düzenekte ≈ 2,1 s), dönüş geçişi `T_ret` = en büyük
/// ACK'in (129 B + 28) 62 B/s'de serileşmesi + 300 ms. İlk yazımda `T_ack` bütçe formülündendi
/// (`budgeted_ack_interval_ns`, ≈ 1,3 s); düzeneğin gerçek kadansı daha seyrek çıktı, formül aynı
/// kaldı. Düşüşten sonra M'si tamamen düşüş sonrası varışlardan oluşan ilk ACK en
/// geç üç ACK aralığı + bir dönüş geçişi sonra gelir:
/// * yakınsama (tahmin gerçek hattın %10 içinde) ≤ düşüş + 3·T_ack + T_ret;
/// * yakınsamadan 2 s sonra darboğaz beklemesi ≤ iki tam datagramın gerçek hatta serileşmesi;
/// * yakınsamadan 9 s sonra planlanan PTT demetleri sıralı teslimde ≤ 1 s (düşüş anında kuyrukta
///   düşen demetlerin ARQ kurtarması iki ACK turu sürer).
///
/// **Daralma anı (İŞ-35 AÇIK 3).** Düşüşten (8 s) itibaren en kötü PTT demeti ve düşüşten hemen
/// sonra sunulan metin ([`DROP_TEXT_AT_NS`], 8,4 s) kabul sınırlarıyla (1 s, 1 s) iddia edilir.
/// PTT iddiası bu düzenekte FİZİKSEL OLARAK SAĞLANAMAZ ve test bu yüzden kırmızıdır (gizlenmez).
/// Alt sınır, hiçbir gönderici politikasına bağlı olmadan:
/// * Düşüşe dek gönderici `S` = 12 500 B/s'de gönderir (dürüst dosya sınırı 14 s bunu ister: bu
///   düzenekte dürüst dosya `S` = 12 500'de 12,26–14,74 s sürüyor, (a)'nın aday kolu). Gerçek hat `L` = 6 250: FIFO
///   kuyruğu göndericinin tepkisine dek `S/L − 1` = 1 s/s büyür.
/// * Algılama gecikmesi `D` (düşüşten göndericinin ilk karar verebildiği ana): ileri yayılım
///   0,3 s, çözünürlüğü aşan artış (≥ bir MTU serileşmesi ≈ 0,1 s), ACK kadansı (0…`T_ack`),
///   ACK'in 62 B/s'de serileşmesi (en küçük çerçeve 37 + 28 B → 1,05 s; burada 65–129 B → 1,5–2,5 s)
///   ve dönüş yayılımı 0,3 s toplamı. En iyi durumda `D` ≥ 0,3 + 0,1 + 0 + 1,05 + 0,3 = 1,75 s; bu düzenekte
///   (ACK aralığı ≈ 2,1 s, çerçeve ≈ 2 s) ≈ 3,3–4,1 s (ölçülen ilk örnek 11,25–12,08 s).
/// * Algılama anında kuyruk ≥ `(S/L − 1)·D` ≥ 1,75 s. FIFO'dur: o anda kuyruğa girmiş bir PTT
///   demeti, gönderici her şeyi durdursa da, kuyruğun önündeki baytları bekler: gecikme ≥ 1,75 s +
///   0,3 s yayılım ≥ 2,05 s > 1 s. FIFO 64 paketle dolunca (≈ 2,9 s) kuyrukta düşen PTT kopyaları
///   ARQ turunu bekler (daha da geç).
/// * PTT ≤ 1 s için kuyruk ≤ 1 − 0,3 − demetin serileşmesi (≈ 0,01 s) ≈ 0,69 s kalmalıdır; buna
///   düşüş anında izinli gönderim `S ≤ L·(1 + 0,69/D)`: en iyi `D` = 1,75 s ile 8 714 B/s, bu
///   düzeneğin `D` ≈ 3,3 s'siyle ≈ 7 560 B/s. İkisi de dürüst dosya sınırının istediği 12 500'ün
///   altında: iki kabul sınırı (dürüst dosya 14 s ve daralma anında PTT 1 s) bu fizik altında
///   birlikte sağlanamaz. Sınırlar sonuca göre değiştirilmedi.
/// * Metin (8,4 s, kopyasız öncelikli birim): kuyruk 8,4 s'de ≈ 0,4 s → ≈ 0,7 s; ilk iletimi
///   rastgele kayıpta düşerse (%20) kurtarma bir geri bildirim turu (≥ `D`) bekler ve 1 s'yi aşar:
///   metin iddiası tohuma bağlıdır, fiziksel olarak garanti edilemez.
///
/// Düşüşten yakınsamaya dek kuyruk FIFO'yla (64 paket) sınırlıdır; bu aralıkta PTT 1 s'yi aşar.
/// Bu, kullanılan geri bildirim gecikmesinin (≈ 3–4 s) ve FIFO modelinin sonucudur.
///
/// Karşı-olgu: eski cephe tahmincisi aynı koşuda yakınsama sınırını üç tohumda da aşar (tahmin
/// düşüşten 24–26 s sonra oturur).
///
/// **Alıcı: ürün alıcısı ([`RxModel::PRODUCT`]; koordinatör kararı #175/#236 7088316519).** Bu
/// test ve (d-2) aday ve karşı-olgu kollarında ürün çalışma zamanının 0x15 alıcısıyla ölçer
/// (bütçe dönüş hattı 62 B/s). Neden: [`RxModel::Mirror`] ACK bütçesini senaryonun
/// `ack_return_bw`'sinden (4 × 62 B/s) alır ve ACK aralığı ortalaması ≈ 2,0–2,1 s verir; ürün
/// alıcısı aynı koşuda ≈ 4,9–5,3 s verir (#236 bulgusu: ayna ürünün geri bildirimini iyimser
/// ölçüyordu). Senaryo, tohum, kayıp modeli (LCG), kopyalı PTT yükü, sınırların formülleri ve
/// iddia metinleri değişmedi; yukarıdaki "≈ 2,1 s" gibi kadans değerleri aynanın ölçümüdür.
#[test]
fn b_real_capacity_drop_is_detected_and_the_queue_drains() {
    let t_ret = (129 + OVH) * SEC / PROFILE_DOWN + ONE_WAY_NS;
    let wait_bound = 2 * (MTU + OVH) * SEC / DROP_TO;
    let mut from_drop = Vec::new();
    // [ÖLÇÜM REJİMİ] Tohum başı gövde; döner: (tohum, düşüşten itibaren PTT, metin).
    let body = |seed: u64| -> (u64, u64, u64) {
        let sc = Scenario {
            text_at_ns: Some(DROP_TEXT_AT_NS),
            rx: RxModel::PRODUCT,
            ..drop_scenario(seed, true)
        };
        let o = run(&sc);
        report("b/aday", &sc, &o);
        let t_ack = o
            .acks_at
            .windows(2)
            .filter(|w| w[1] <= DROP_AT_NS)
            .map(|w| w[1] - w[0])
            .max()
            .expect("düşüşten önce ACK'ler");
        let conv_bound = DROP_AT_NS + 3 * t_ack + t_ret;
        let conv = converged_at(&o, DROP_TO).expect("yakınsadı");
        assert!(
            conv <= conv_bound,
            "tohum {seed}: yakınsama {} (sınır {})",
            secs(conv),
            secs(conv_bound)
        );
        let end = o.rate_at_end().expect("ölçüldü");
        assert!(end * 10 <= DROP_TO * 11, "tohum {seed}: son tahmin {end}");
        let w = o.max_wait_between(conv + 2 * SEC, u64::MAX);
        assert!(
            w <= wait_bound,
            "tohum {seed}: yakınsama sonrası bekleme {}",
            secs(w)
        );
        let ptt = o.voice_max_from(conv + 9 * SEC);
        assert!(
            ptt <= PTT_BOUND_NS,
            "tohum {seed}: yakınsama sonrası PTT {}",
            secs(ptt)
        );
        let ptt_drop = o.voice_max_from(DROP_AT_NS);
        let text = o.text_delay_ns.unwrap_or(u64::MAX);
        println!(
            "B/daralma-anı tohum {seed}: PTT(≥ 8 s) en kötü {} metin(8,4 s) {} yakınsama {} \
             düşüşten {}",
            secs(ptt_drop),
            secs(text),
            secs(conv),
            secs(conv - DROP_AT_NS)
        );
        let control_sc = Scenario {
            rx: RxModel::PRODUCT,
            ..drop_scenario(seed, false)
        };
        let control = run(&control_sc);
        report("b/karşı-olgu", &control_sc, &control);
        let c_conv = converged_at(&control, DROP_TO).unwrap_or(u64::MAX);
        assert!(
            c_conv > conv_bound,
            "karşı-olgu tohum {seed}: eski tahminci de sınırda yakınsadı ({})",
            secs(c_conv)
        );
        (seed, ptt_drop, text)
    };
    // [ÖLÇÜM REJİMİ] `KAMA_SLS_SEEDS` ek tohumları: aynı ölçütler (daralma anı dahil), rapor;
    // varsayılan tohumlardan ÖNCE koşar (varsayılan tohumun paniği ek tohumları kesmesin).
    for seed in tohum::extra_seeds("KAMA_SLS_SEEDS", 1..=3) {
        tohum::report_seed("sls/b", seed, || {
            let (_, ptt, text) = body(seed);
            assert!(
                ptt <= PTT_BOUND_NS && text <= TEXT_BOUND_NS,
                "ÇÖZÜLMEDİ (fiziksel alt sınır) düşüşten itibaren PTT {} metin {}",
                secs(ptt),
                secs(text)
            );
        });
    }
    for seed in 1..=3u64 {
        from_drop.push(body(seed));
    }
    // [İŞ-35 AÇIK 3] Daralma anından itibaren kabul sınırları (belge: fiziksel alt sınır).
    for &(seed, ptt, text) in &from_drop {
        assert!(
            ptt <= PTT_BOUND_NS && text <= TEXT_BOUND_NS,
            "ÇÖZÜLMEDİ (fiziksel alt sınır, test belgesi) tohum {seed}: düşüşten itibaren \
             PTT {} metin {}: {:?}",
            secs(ptt),
            secs(text),
            from_drop
                .iter()
                .map(|&(s, p, t)| (s, secs(p), secs(t)))
                .collect::<Vec<_>>()
        );
    }
}

/// (c) Gönderici kapasitenin altında sunuyor (dosya birimleri 400 ms'de bir, ≈ 2,6 kB/s, artı
/// PTT), dönüş gecikmesi artıyor: düşük sunum hızı hat kapasitesi sanılmaz.
///
/// Karşı-olgu: eski cephe tahmincisi hattı üç tohumda da sunum hızına indirir.
#[test]
fn c_a_low_offered_rate_is_not_taken_as_capacity() {
    let body = |seed: u64| {
        let sc = Scenario {
            rev_delay_plan: REV_DELAY_PLAN.to_vec(),
            file_units: 30,
            file_gap_ns: 400 * MS,
            voice_until_ns: 22 * SEC,
            ack_return_bw: 4 * PROFILE_DOWN,
            ..Scenario::honest(seed)
        };
        let o = run(&sc);
        report("c/aday", &sc, &o);
        assert!(never_cut(&o), "tohum {seed}: {:?}", o.rate_trace);
        let control = Scenario {
            interval: false,
            ..sc
        };
        let oc = run(&control);
        report("c/karşı-olgu", &control, &oc);
        assert!(
            !never_cut(&oc),
            "karşı-olgu tohum {seed}: eski tahminci kesmedi"
        );
    };
    for seed in tohum::extra_seeds("KAMA_SLS_SEEDS", 1..=3) {
        tohum::report_seed("sls/c", seed, || body(seed));
    }
    for seed in 1..=3u64 {
        body(seed);
    }
}

/// (d-1) %20 rastgele kayıp, dürüst hat, gönderici tavanda, dönüş gecikmesi sabit: kayıp alınan
/// baytı düşürür ama kuyruk artışı üretmez; ölçüm geçerli ve hat düşürülmez. Davranışı gösterir
/// (eski tahminci de bu koşuda kesmez: gönderimin baytıyla sayar).
#[test]
fn d1_random_loss_is_not_queue_growth() {
    let body = |seed: u64| {
        let sc = Scenario {
            file_units: 120,
            voice_until_ns: 15 * SEC,
            ack_return_bw: 4 * PROFILE_DOWN,
            ..Scenario::honest(seed)
        };
        let o = run(&sc);
        report("d1/aday", &sc, &o);
        let (checks, samples, _) = o.interval.expect("kural kurulu");
        assert!(checks >= 5, "tohum {seed}: ölçülen aralık {checks}");
        assert_eq!(samples, 0, "tohum {seed}: rastgele kayıp örnek verdi");
        assert!(never_cut(&o), "tohum {seed}: {:?}", o.rate_trace);
    };
    for seed in tohum::extra_seeds("KAMA_SLS_SEEDS", 1..=3) {
        tohum::report_seed("sls/d1", seed, || body(seed));
    }
    for seed in 1..=3u64 {
        body(seed);
    }
}

/// (d-2) Kuyruk taşması: (b)'nin düşüşünde 64 paketlik FIFO dolar ve kuyrukta datagram düşer. M'de
/// kuyrukta düşen seq'ler varış süresine girmez, tahmin göndericinin baytıyla yapılır (taşmanın
/// olduğu aralıkta tahmin gerçek hattın üstünde kalır). Davranış: taşma olur, yine de tahmin
/// gerçek hatta oturur ve bir daha taşma olmaz.
///
/// Alıcı: ürün alıcısı ([`RxModel::PRODUCT`]); neden ve karar (b)'nin belgesinde.
#[test]
fn d2_queue_overflow_still_converges_and_stops_overflowing() {
    for seed in 1..=3u64 {
        let sc = Scenario {
            rx: RxModel::PRODUCT,
            ..drop_scenario(seed, true)
        };
        let o = run(&sc);
        assert!(
            o.drops_queue > 0,
            "tohum {seed}: taşma olmadı (senaryo sınamıyor)"
        );
        let conv = converged_at(&o, DROP_TO).expect("yakınsadı");
        let w = o.max_wait_between(conv + 2 * SEC, u64::MAX);
        let fifo_ns = 64 * (VOICE_UNIT + OVH) * SEC / DROP_TO;
        assert!(
            w < fifo_ns,
            "tohum {seed}: yakınsamadan sonra kuyruk dolu ({})",
            secs(w)
        );
    }
}

/// (d-3) Yeniden sıralama (%3: bir datagram bir sonrakinden sonra işlenir): m_first geç gelirse
/// `rx_span` kısalır, ölçüm daralmayı küçük gösterir (güvenli taraf). Dürüst hatta dönüş
/// gecikmesi artarken hat düşürülmez; gerçek 6 250'de koruma yine ölçülen hatta oturur.
///
/// Karşı-olgu (dürüst hat): eski cephe tahmincisi üç tohumda da keser.
#[test]
fn d3_reordering_keeps_the_measurement_on_the_safe_side() {
    for seed in 1..=3u64 {
        let sc = Scenario {
            rev_delay_plan: REV_DELAY_PLAN.to_vec(),
            reorder_permille: 30,
            voice_until_ns: 25 * SEC,
            ack_return_bw: 4 * PROFILE_DOWN,
            ..Scenario::honest(seed)
        };
        let o = run(&sc);
        report("d3/aday", &sc, &o);
        assert!(never_cut(&o), "tohum {seed}: {:?}", o.rate_trace);
        let control = Scenario {
            interval: false,
            ..sc.clone()
        };
        let oc = run(&control);
        report("d3/karşı-olgu", &control, &oc);
        assert!(
            !never_cut(&oc),
            "karşı-olgu tohum {seed}: eski tahminci kesmedi"
        );
        let slow = Scenario {
            fwd_plan: vec![(0, DROP_TO)],
            file_units: 80,
            voice_until_ns: 20 * SEC,
            rev_delay_plan: vec![(0, ONE_WAY_NS)],
            ..sc
        };
        let os = run(&slow);
        report("d3/6250", &slow, &os);
        let end = os.rate_at_end().expect("ölçüldü");
        assert!(
            end * 10 <= DROP_TO * 11,
            "tohum {seed}: 6 250'de son tahmin {end}"
        );
    }
}

/// [İŞ-35 AÇIK 1] Aralık kipinde ölçümsüz ACK dizisi + dönüş gecikmesi artışı, ileri hat sabit
/// (dürüst 12 500): (a)'nın koşusu, alıcı 5–13 s arasında çıkardığı ACK'lerde ölçüm taşımaz
/// (göndericiye üst üste en az iki ölçümsüz ACK; dizi ürün çizelgesinin 6 s ve 9 s basamaklarını
/// kapsar). Ölçüm yokluğu cephe tahmininin doğru olduğu anlamına gelmez: hat düşürülmez (korunan
/// hız ve gönderim tavanı beyanın %95'inin altına inmez).
///
/// Karşı-olgu (aynı koşu, ölçüm aralığı hiç verilmeden): cephe tahmincisi en az bir tohumda keser
/// (senaryo kusuru üretir).
#[test]
fn e1_unmeasured_acks_do_not_bring_back_the_return_delay_cut() {
    let mut control_cut = false;
    for seed in 1..=3u64 {
        let sc = Scenario {
            rev_delay_plan: REV_DELAY_PLAN.to_vec(),
            voice_until_ns: 25 * SEC,
            ack_return_bw: 4 * PROFILE_DOWN,
            no_interval: Some((5 * SEC, 13 * SEC)),
            ..Scenario::honest(seed)
        };
        let o = run(&sc);
        report("e1/aday", &sc, &o);
        let (run_len, _, _) = o.longest_unmeasured_run();
        println!(
            "E1 tohum {seed}: ölçümsüz dizi {run_len} ACK, tavan izi {:?}",
            o.pace_trace
        );
        assert!(run_len >= 2, "tohum {seed}: düzenek ölçümsüz dizi kurmadı");
        assert!(
            never_cut(&o),
            "tohum {seed}: dürüst hat ölçümsüz dizide düşürüldü: {:?}",
            o.rate_trace
        );
        assert!(
            o.min_pace() * 20 >= PROFILE_UP * 19,
            "tohum {seed}: gönderim tavanı düşürüldü: {:?}",
            o.pace_trace
        );
        let control = Scenario {
            interval: false,
            ..sc
        };
        let oc = run(&control);
        report("e1/karşı-olgu", &control, &oc);
        control_cut |= !never_cut(&oc);
    }
    assert!(
        control_cut,
        "karşı-olgu: cephe tahmincisi bu senaryoda kesmedi"
    );
}

/// [İŞ-35 AÇIK 1] Ölçüm uzun süre yokken gerçek daralma: (b)'nin düşüşü (8 s, 12 500 → 6 250),
/// alıcı 8–19 s arasında çıkardığı ACK'lerde ölçüm taşımaz (göndericiye üst üste en az üç ölçümsüz
/// ACK). Koruma kuyruğu sınırlı tutar; ölçüm dönünce hat ölçülür.
///
/// Sınırlar (varsayımlarla):
/// * `t_gap` = dizinin ikinci ölçümsüz ACK'inin göndericiye varışı (ölçüm boşluğunun göndericide
///   ilk kanıtlanabildiği an; tek ölçümsüz ACK alıcının o ACK'te ölçemediği olağan durumdur).
///   O ana dek kuyruk (b)'deki gibi büyür (algılama yok); `t_gap`'teki kuyruk `Q_gap` ≤ o ana dek
///   ölçülen en büyük darboğaz beklemesi (FIFO ile sınırlı).
/// * `t_gap + Q_gap + 1 s`'den ölçümün göndericiye döndüğü ana (`t_back`) dek darboğaz beklemesi
///   ≤ 1 s − 0,3 s ileri yayılım = 0,7 s (PTT sınırının yapısal payı). Varsayım: gerçek hat gönderim
///   tavanının yarısından yavaş değil (başlangıç bütçesinin varsayımı; `line_guard` modül belgesi);
///   kuyruk kipe girişte `Q_gap` ile boşaltılır, 1 s boşaltmanın ve ilk patlamanın payıdır.
/// * Ölçüm dönünce: yakınsama ≤ `t_back` + 3·T_ack + T_ret ((b)'nin formülü, ölçümün dönüşünden);
///   yakınsamadan 2 s sonra bekleme ≤ iki tam datagram; yakınsamadan 9 s sonra PTT ≤ 1 s.
#[test]
fn e2_a_long_unmeasured_gap_on_a_real_drop_keeps_the_queue_bounded() {
    let t_ret = (129 + OVH) * SEC / PROFILE_DOWN + ONE_WAY_NS;
    let wait_bound = 2 * (MTU + OVH) * SEC / DROP_TO;
    let gap_wait_bound = PTT_BOUND_NS - ONE_WAY_NS;
    for seed in 1..=3u64 {
        let sc = Scenario {
            no_interval: Some((DROP_AT_NS, 19 * SEC)),
            ..drop_scenario(seed, true)
        };
        let o = run(&sc);
        report("e2/aday", &sc, &o);
        let (run_len, t_gap, t_back) = o.longest_unmeasured_run();
        let (t_gap, t_back) = (
            t_gap.expect("ikinci ölçümsüz ACK"),
            t_back.expect("ölçüm döndü"),
        );
        let q_gap = o.max_wait_between(0, t_gap);
        let gap_from = t_gap + q_gap + SEC;
        let w_gap = o.max_wait_between(gap_from, t_back);
        println!(
            "E2 tohum {seed}: ölçümsüz dizi {run_len} ACK, t_gap {} Q_gap {} boşluk beklemesi \
             ({}–{}) {} tavan izi {:?}",
            secs(t_gap),
            secs(q_gap),
            secs(gap_from),
            secs(t_back),
            secs(w_gap),
            o.pace_trace
        );
        assert!(
            run_len >= 3,
            "tohum {seed}: düzenek uzun ölçümsüz dizi kurmadı"
        );
        assert!(
            w_gap <= gap_wait_bound,
            "tohum {seed}: ölçüm boşluğunda kuyruk sınırsız: {} (sınır {})",
            secs(w_gap),
            secs(gap_wait_bound)
        );
        let t_ack = o
            .acks_at
            .windows(2)
            .filter(|w| w[1] <= DROP_AT_NS)
            .map(|w| w[1] - w[0])
            .max()
            .expect("düşüşten önce ACK'ler");
        let conv_bound = t_back + 3 * t_ack + t_ret;
        let conv = converged_at(&o, DROP_TO).expect("yakınsadı");
        assert!(
            conv <= conv_bound,
            "tohum {seed}: yakınsama {} (sınır {})",
            secs(conv),
            secs(conv_bound)
        );
        let w = o.max_wait_between(conv + 2 * SEC, u64::MAX);
        assert!(
            w <= wait_bound,
            "tohum {seed}: yakınsama sonrası bekleme {}",
            secs(w)
        );
        let ptt = o.voice_max_from(conv + 9 * SEC);
        assert!(
            ptt <= PTT_BOUND_NS,
            "tohum {seed}: yakınsama sonrası PTT {}",
            secs(ptt)
        );
    }
}

/// [İŞ-35 AÇIK 3] Küçük FIFO (8 paket), (b)'nin düşüşü (12 500 → 6 250): kuyruk hemen dolar ve
/// sabit kalır (`g ≈ 0`), fazlalık kuyrukta düşer. "Kuyruk büyümüyor" tek başına "hat yeterli"
/// demek değildir. Sınırlar (b)'ninkiler: yakınsama ≤ düşüş + 3·T_ack + T_ret; yakınsamadan 2 s
/// sonra kuyrukta düşme yok ve bekleme ≤ iki tam datagram; yakınsamadan 9 s sonra PTT ≤ 1 s.
///
/// Kanıt girdisi: aralığın teslim kesri, artış örneğinden sonra rastgele kayıp tabanına göre aşırı
/// ise taşma örneği (`line_guard` modül belgesi, "Taşma"). İŞ-34 kuralıyla tohum 1'de yakınsama
/// 53,7 s; taşma örneği kapatılınca (karşı-olgu, cephe dönüşü olmadan) hiç yakınsamıyor.
#[test]
fn d4_a_full_small_fifo_is_detected_and_stops_overflowing() {
    let t_ret = (129 + OVH) * SEC / PROFILE_DOWN + ONE_WAY_NS;
    let wait_bound = 2 * (MTU + OVH) * SEC / DROP_TO;
    for seed in 1..=3u64 {
        let sc = Scenario {
            queue_pkts: 8,
            ..drop_scenario(seed, true)
        };
        let o = run(&sc);
        report("d4/aday", &sc, &o);
        let t_ack = o
            .acks_at
            .windows(2)
            .filter(|w| w[1] <= DROP_AT_NS)
            .map(|w| w[1] - w[0])
            .max()
            .expect("düşüşten önce ACK'ler");
        let conv_bound = DROP_AT_NS + 3 * t_ack + t_ret;
        let conv = converged_at(&o, DROP_TO);
        println!(
            "D4 tohum {seed}: yakınsama {} (sınır {}) kuyrukta düşen {} (yakınsamadan 2 s sonra {})",
            conv.map_or("YOK".to_string(), secs),
            secs(conv_bound),
            o.drops_queue,
            conv.map_or(0, |c| o.drops_between(c + 2 * SEC, u64::MAX))
        );
        let conv = conv.expect("yakınsadı");
        assert!(
            conv <= conv_bound,
            "tohum {seed}: yakınsama {} (sınır {})",
            secs(conv),
            secs(conv_bound)
        );
        assert_eq!(
            o.drops_between(conv + 2 * SEC, u64::MAX),
            0,
            "tohum {seed}: yakınsamadan sonra taşma sürüyor"
        );
        let w = o.max_wait_between(conv + 2 * SEC, u64::MAX);
        assert!(
            w <= wait_bound,
            "tohum {seed}: yakınsama sonrası bekleme {}",
            secs(w)
        );
        let ptt = o.voice_max_from(conv + 9 * SEC);
        assert!(
            ptt <= PTT_BOUND_NS,
            "tohum {seed}: yakınsama sonrası PTT {}",
            secs(ptt)
        );
    }
}

/// [Görev 3] Dürüst profil, dosya ve PTT; bir PTT demetinin (demet 40, 8,5 s) ilk beş iletimi hatta
/// düşer, başka kayıp yok. Ölçütler ürünün kabul ölçütleridir: bütün demetler sıralı teslimde
/// ≤ 1 s, metin ≤ 1 s, dosya ≤ 14 s.
///
/// * Ürün kuralı (beyan hızında 7 iletim): altıncı ve yedinci iletim demeti 1 s içinde taşır.
/// * Karşı-olgu (2026-11-16 kuralı, 5 iletim): kurtarma ACK turunu bekler; demet ve ardındakiler
///   1 s'yi aşar.
///
/// Bant bedeli raporlanır (ileri hatta PTT tel baytı ve dosya süresi, iki kural).
#[test]
fn five_lost_ptt_transmissions_are_covered_within_the_bounds() {
    let five_lost = |copies, spacing_ns, scale| Scenario {
        loss_permille: 0,
        targeted_drop: Some((40, 5)),
        text_at_ns: Some(8_500 * MS),
        voice_until_ns: 20 * SEC,
        copies,
        spacing_ns,
        copy_scale_min: scale,
        ..Scenario::honest(1)
    };
    let sc = five_lost(PRODUCT_COPIES, PRODUCT_SPACING_NS, Some(PRODUCT_MIN_COPIES));
    let o = run(&sc);
    report("görev3/ürün", &sc, &o);
    let old = five_lost(OLD_COPIES, OLD_SPACING_NS, None);
    let oo = run(&old);
    report("görev3/eski", &old, &oo);
    let file = o.file_done_ns.expect("dosya bitti");
    println!(
        "GÖREV3 bant: PTT tel {} B (eski {} B, +{} B); dosya {} (eski {})",
        o.ptt_wire_bytes,
        oo.ptt_wire_bytes,
        o.ptt_wire_bytes - oo.ptt_wire_bytes,
        secs(file),
        oo.file_done_ns.map_or("YOK".to_string(), secs)
    );
    assert!(
        o.voice_max_from(0) <= PTT_BOUND_NS,
        "PTT {}",
        secs(o.voice_max_from(0))
    );
    assert!(o.text_delay_ns.is_some_and(|d| d <= TEXT_BOUND_NS), "metin");
    assert!(file <= FILE_BOUND_NS, "dosya {}", secs(file));
    assert!(
        oo.voice_max_from(0) > PTT_BOUND_NS,
        "karşı-olgu: beş iletimle demet sınırda kaldı"
    );
}

// ---------------------------------------------------------------------------------------------
// [İŞ-35 AÇIK 2] PTT koruması tükendiğinde kurtarma.
// ---------------------------------------------------------------------------------------------

/// Bütün koruma iletimleri düşen demet (8,5 s'de planlanır).
const LOST_BUNDLE: u64 = 40;
/// Ürün kuralında beyan hızındaki toplam iletim (asıl + 6 kopya).
const PRODUCT_TX: u32 = PRODUCT_COPIES as u32 + 1;

/// Tam kaybın kurtarma izi.
#[derive(Debug)]
struct Recovery {
    planned: u64,
    /// Demetin ilk `n` iletimi (hepsi hatta düştü).
    protect: Vec<(PttTx, TransmitKind)>,
    /// Alıcının deliği gördüğünü gösteren ilk ACK: en büyüğü asıl iletimin seq'inden büyük.
    hole_ack: Option<AckRec>,
    /// Bütün koruma iletimlerinin ardından alınanı gösteren ilk ACK: en büyüğü son koruma
    /// iletiminin seq'inden büyük.
    gap_ack: Option<AckRec>,
    /// Göndericinin asıl iletimi kayıp ilan ettiği an (iz).
    declared: Option<(u64, EmitCause)>,
    /// Koruma iletimlerinden sonraki ilk iletim (kurtarma).
    rtx: Option<(PttTx, TransmitKind)>,
    /// Demetin alıcıya ilk varışı.
    arrival: Option<u64>,
    /// Sıralı teslim gecikmesi.
    played: Option<u64>,
}

fn recovery_of(o: &Outcome, bundle: u64, n: usize) -> Recovery {
    let txs: Vec<(PttTx, TransmitKind)> = o
        .ptt_tx
        .iter()
        .copied()
        .filter(|(p, _)| p.unit == bundle)
        .collect();
    let protect: Vec<_> = txs.iter().copied().take(n).collect();
    let s0 = protect.first().map_or(u64::MAX, |(p, _)| p.seq);
    let s_last = protect.last().map_or(u64::MAX, |(p, _)| p.seq);
    let hole_ack = o.acks.iter().copied().find(|a| a.largest > s0);
    let gap_ack = o.acks.iter().copied().find(|a| a.largest > s_last);
    let declared = o
        .emit_log
        .iter()
        .find(|e| {
            e.seq == s0
                && matches!(
                    e.cause,
                    EmitCause::LossPacketThreshold | EmitCause::LossTimeThreshold
                )
        })
        .map(|e| (e.at_ns, e.cause));
    let planned = VOICE_START_NS + bundle * VOICE_PERIOD_NS;
    let k = usize::try_from(bundle).expect("küçük");
    Recovery {
        planned,
        protect,
        hole_ack,
        gap_ack,
        declared,
        rtx: txs.get(n).copied(),
        arrival: o.voice_first.get(k).copied().flatten(),
        played: o.voice.get(k).and_then(|&(_, d)| d),
    }
}

fn print_recovery(tag: &str, o: &Outcome, r: &Recovery) {
    let rel = |t: u64| format!("{:+.3}", (t as f64 - r.planned as f64) / SEC as f64);
    println!(
        "KURTARMA {tag}: demet {} planlı {}",
        (r.planned - VOICE_START_NS) / VOICE_PERIOD_NS,
        secs(r.planned)
    );
    for (p, k) in &r.protect {
        println!(
            "  koruma seq {} {:?} ver {} bit {} varır {}",
            p.seq,
            k,
            rel(p.at),
            p.done.map_or("kuyrukta düştü".to_string(), rel),
            p.delivered
        );
    }
    let ack = |a: &Option<AckRec>| {
        a.map_or("YOK".to_string(), |a| {
            format!(
                "alıcı verdi {} serileşme {} varış {} udp {} en büyük {}",
                rel(a.sent),
                rel(a.start),
                rel(a.arrival),
                a.udp,
                a.largest
            )
        })
    };
    println!("  delik ACK'i: {}", ack(&r.hole_ack));
    println!("  boşluk ACK'i: {}", ack(&r.gap_ack));
    println!("  ilan: {:?}", r.declared.map(|(t, c)| (rel(t), c)));
    println!(
        "  kurtarma: {:?}",
        r.rtx
            .map(|(p, k)| (p.seq, k, rel(p.at), p.done.map(rel), p.delivered))
    );
    println!(
        "  varış {} sıralı teslim {}",
        r.arrival.map_or("YOK".to_string(), rel),
        r.played.map_or("YOK".to_string(), secs)
    );
    let behind: Vec<String> = o
        .voice
        .iter()
        .filter(|&&(p, d)| p > r.planned && d.is_none_or(|d| d > PTT_BOUND_NS))
        .map(|&(p, d)| {
            format!(
                "{}:{}",
                (p - VOICE_START_NS) / VOICE_PERIOD_NS,
                d.map_or("YOK".to_string(), secs)
            )
        })
        .collect();
    println!(
        "  ardındaki 1 s aşan demetler ({}): {:?}",
        behind.len(),
        behind
    );
    let gaps: Vec<u64> = o
        .acks
        .windows(2)
        .map(|w| w[1].arrival - w[0].arrival)
        .collect();
    println!(
        "  ACK sayısı {} aralık min {} max {}  udp min {} max {}",
        o.acks.len(),
        secs(gaps.iter().copied().min().unwrap_or(0)),
        secs(gaps.iter().copied().max().unwrap_or(0)),
        o.acks.iter().map(|a| a.udp).min().unwrap_or(0),
        o.acks.iter().map(|a| a.udp).max().unwrap_or(0),
    );
}

fn all_lost(ack_bw: u64, file_at_ns: u64) -> Scenario {
    Scenario {
        loss_permille: 0,
        targeted_drop: Some((LOST_BUNDLE, PRODUCT_TX)),
        text_at_ns: Some(8_600 * MS),
        file_at_ns,
        voice_until_ns: 20 * SEC,
        ack_return_bw: ack_bw,
        diag: true,
        ..Scenario::honest(1)
    }
}

/// ACK kadansının iki kolu (alıcının ACK bütçesinin hesaplandığı dönüş hızı) ve dosyanın PTT'yle
/// eşzamanlı akıp akmadığı: (ad, ACK bütçesi B/s, dosyanın sunum anı).
const RECOVERY_ARMS: [(&str, u64, u64); 4] = [
    ("seyrek/boşta", PROFILE_DOWN, 0),
    ("sık/boşta", 4 * PROFILE_DOWN, 0),
    ("seyrek/dosya", PROFILE_DOWN, 7 * SEC),
    ("sık/dosya", 4 * PROFILE_DOWN, 7 * SEC),
];

/// Göndericide boşluğu gösteren ACK'ten sonra kurtarma iletiminin hattı terk etmesine dek izin
/// verilen en büyük süre: hatta o an serileşen bir tam datagram (kesilemez) + kurtarma iletiminin
/// kendi serileşmesi (beyan hızında) + bir benzetim adımı.
const HOLE_TO_LINE_EXIT_NS: u64 =
    (MTU + OVH) * SEC / PROFILE_UP + (VOICE_UNIT + OVH) * SEC / PROFILE_UP + MS;

/// [İŞ-35 AÇIK 2 · (1)] Bir PTT demetinin bütün koruma iletimleri (ürün kuralı: 7) düşer. Alıcının
/// deliği gördüğünü gösteren İLK ACK göndericiye vardıktan sonra kurtarma iletimi gecikmeden ve
/// öncelikli çıkar: hattı terk etmesi ≤ ACK varışı + [`HOLE_TO_LINE_EXIT_NS`].
///
/// Tarama: dört kol × 30 demet (30..60; demetin planlı anı ACK kadansına göre kayar). Bazı demetlerde
/// deliği gösteren ilk ACK'in en büyük seq'i asıl iletimden yalnız 1–2 büyüktür (alıcının sırasız
/// varışta verdiği ACK): paket eşiği (3) tutmaz. Düzeltmeden önce bu demetlerin kurtarması zaman
/// eşiğini (9/8·srtt) bekliyordu (129–175 ms; ACK gelmiş, hat boş). Test o kümenin var olduğunu da
/// iddia eder (senaryo kusuru sınıyor).
///
/// Ayrıca: deliği gösteren ACK'ten sonraki 1 s içinde birim tam bir kez yeniden iletilir (erken
/// kayıt ve dedektörün sonraki ilanı çift gönderim üretmez).
///
/// PTO probu deliği gösteren ACK'ten ÖNCE çıktıysa (seyrek kolda ACK aralığı ≈ 5 s, PTO ≈ 3,4 s) bu
/// iddia o demet için boştur ve sayılmaz.
#[test]
fn all_lost_ptt_recovery_leaves_on_the_first_ack_that_shows_the_hole() {
    let mut below_threshold = 0usize;
    let mut checked = 0usize;
    let mut worst: Vec<String> = Vec::new();
    let mut unmarked: Vec<String> = Vec::new();
    let mut doubled: Vec<String> = Vec::new();
    for (tag, bw, fat) in RECOVERY_ARMS {
        for b in 30..60u64 {
            let sc = Scenario {
                targeted_drop: Some((b, PRODUCT_TX)),
                ..all_lost(bw, fat)
            };
            let o = run(&sc);
            let r = recovery_of(&o, b, PRODUCT_TX as usize);
            assert_eq!(
                r.protect.len(),
                PRODUCT_TX as usize,
                "{tag} demet {b}: iletim sayısı"
            );
            assert!(
                r.protect.iter().all(|(p, _)| !p.delivered),
                "{tag} demet {b}: koruma iletimi vardı"
            );
            let hole = r.hole_ack.expect("deliği gösteren ACK");
            let (rtx, _) = r.rtx.expect("kurtarma iletimi");
            assert!(rtx.delivered, "{tag} demet {b}: kurtarma iletimi düştü");
            if rtx.at < hole.arrival {
                continue;
            }
            checked += 1;
            let s0 = r.protect[0].0.seq;
            if hole.largest - s0 < adaptive_transport::loss::PACKET_THRESHOLD {
                below_threshold += 1;
            }
            if hole.largest - s0 < adaptive_transport::loss::PACKET_THRESHOLD
                && !o.emit_log.iter().any(|e| {
                    e.seq == s0 && e.cause == EmitCause::PriorityHeadHole && e.at_ns == hole.arrival
                })
            {
                unmarked.push(format!("{tag} demet {b}"));
            }
            // Erken kayıt ile dedektörün sonraki ilanı birimi iki kez yeniden göndermez: deliği
            // gösteren ACK'ten sonraki 1 s içinde (sonraki ACK ≥ 1 s sonra) tek yeniden iletim.
            let retx = o
                .ptt_tx
                .iter()
                .filter(|(p, k)| {
                    p.unit == b
                        && *k == TransmitKind::Retransmit
                        && p.at >= hole.arrival
                        && p.at < hole.arrival + SEC
                })
                .count();
            if retx != 1 {
                doubled.push(format!("{tag} demet {b}: {retx}"));
            }
            let exit = rtx.done.expect("hatta") - hole.arrival;
            if hole.largest - s0 < adaptive_transport::loss::PACKET_THRESHOLD {
                println!(
                    "İŞ35/1 eşik altı {tag} demet {b}: en büyük−asıl {} ACK varışı {} → hattı terk {} \
                     (+{} ms)",
                    hole.largest - s0,
                    secs(hole.arrival),
                    secs(rtx.done.unwrap_or(0)),
                    exit / MS
                );
            }
            if exit > HOLE_TO_LINE_EXIT_NS {
                worst.push(format!(
                    "{tag} demet {b}: en büyük−asıl {} ACK varışı {} → hattı terk {} (+{} ms)",
                    hole.largest - s0,
                    secs(hole.arrival),
                    secs(rtx.done.unwrap_or(0)),
                    exit / MS
                ));
            }
        }
    }
    println!("İŞ35/1: sınanan {checked} demet, paket eşiğinin altında delik {below_threshold}");
    for w in &worst {
        println!("İŞ35/1 GECİKME {w}");
    }
    assert!(
        below_threshold > 0,
        "senaryo sınamıyor: deliği gösteren ilk ACK hep paket eşiğinde"
    );
    assert!(checked >= 60, "sınanan demet az: {checked}");
    assert!(
        worst.is_empty(),
        "{} demette kurtarma ACK'ten sonra gecikti (sınır {} ms)",
        worst.len(),
        HOLE_TO_LINE_EXIT_NS / MS
    );
    assert!(
        unmarked.is_empty(),
        "şerit başının deliği ACK'te kaydedilmedi: {unmarked:?}"
    );
    assert!(
        doubled.is_empty(),
        "deliği gösteren ACK'ten sonra 1 s içinde yeniden iletim sayısı 1 değil: {doubled:?}"
    );
}

/// Tam kayıptan sonra ACK'li kurtarmanın fiziksel alt sınırı (demetin planlı anına göre değil, asıl
/// iletimin hattı terk ettiği andan): delik alıcıda en erken asıl iletimin varacağı anda görülür
/// (`ONE_WAY`), en küçük ACK (`ack_udp` + 28 B zarf) 62 B/s dönüş hattında serileşir ve göndericiye
/// varır (`ONE_WAY`), kurtarma iletimi (86 + 28 B) beyan hızında serileşir ve alıcıya varır
/// (`ONE_WAY`). Alıcının ACK bekletmesi, ACK bütçesi ve dönüş hattının kuyruğu SIFIR alınır.
fn ack_recovery_floor_ns(ack_udp: u64) -> u64 {
    3 * ONE_WAY_NS + (ack_udp + OVH) * SEC / PROFILE_DOWN + (VOICE_UNIT + OVH) * SEC / PROFILE_UP
}

/// [İŞ-35 AÇIK 2 · (1)(2)] Ürün kuralı, demet 40'ın yedi iletimi de düşer, başka kayıp yok; ACK
/// kadansı seyrek (bütçe 62 B/s'den, ACK aralığı ≈ 5 s) ve sık (4×62, ≈ 1,1 s), dosya boşta ve
/// PTT'yle eşzamanlı. İddialar:
///
/// * Demet, deliği gösteren ilk ACK'in göndericiye varışından sonra en geç bir ileri geçişte
///   (`HOLE_TO_LINE_EXIT_NS` + 300 ms) alıcıdadır (PTO probu daha önce taşıdıysa daha erken).
/// * Varış fiziksel alt sınırın ([`ack_recovery_floor_ns`], o koşudaki en küçük ACK'le) altında
///   değildir (düzenek sağlaması).
/// * Ardındaki demetler yalnız demet 40'ın arkasında bekler: demet k'nin sıralı teslim gecikmesi
///   ≤ max(demet 40'ın varışı − k'nin planı, 1 s); demet 40 vardıktan sonra planlanan her demet
///   ≤ 1 s. Metin ≤ 1 s, dosya ≤ 14 s.
///
/// Gecikmenin ayrıştırması (alıcının bekletmesi, dönüş kuyruğu, ACK serileşmesi, gönderici, ileri
/// geçiş) raporlanır.
#[test]
fn all_lost_ptt_recovery_follows_the_first_ack_and_only_it_blocks_the_lane() {
    for (tag, bw, fat) in RECOVERY_ARMS {
        let sc = all_lost(bw, fat);
        let o = run(&sc);
        report(tag, &sc, &o);
        let r = recovery_of(&o, LOST_BUNDLE, PRODUCT_TX as usize);
        print_recovery(tag, &o, &r);
        let (p0, _) = r.protect[0];
        let p0_done = p0.done.expect("asıl iletim hatta");
        let hole = r.hole_ack.expect("deliği gösteren ACK");
        let (rtx, rtx_kind) = r.rtx.expect("kurtarma");
        let arrival = r.arrival.expect("demet vardı");
        let ack_min = o.acks.iter().map(|a| a.udp).min().expect("ACK");
        let floor = p0_done + ack_recovery_floor_ns(ack_min);
        println!(
            "İŞ35/2 {tag}: asıl hattı terk {} | delik alıcıda en erken {} | ACK verildi {} \
             (alıcı bekletmesi {} ms) serileşme {} (dönüş kuyruğu {} ms) varış {} (ACK {} B, \
             serileşme {} ms) | kurtarma {:?} çıktı {} hattı terk {} | varış {} | alt sınır {} \
             (en küçük ACK {} B) | sıralı teslim {}",
            secs(p0_done),
            secs(p0_done + ONE_WAY_NS),
            secs(hole.sent),
            hole.sent.saturating_sub(p0_done + ONE_WAY_NS) / MS,
            secs(hole.start),
            (hole.start - hole.sent) / MS,
            secs(hole.arrival),
            hole.udp + OVH,
            (hole.udp + OVH) * 1000 / PROFILE_DOWN,
            rtx_kind,
            secs(rtx.at),
            secs(rtx.done.unwrap_or(0)),
            secs(arrival),
            secs(floor),
            ack_min,
            r.played.map_or("YOK".to_string(), secs)
        );
        assert!(rtx.delivered, "{tag}: kurtarma iletimi düştü");
        assert!(
            arrival >= floor,
            "{tag}: varış fiziksel alt sınırın altında"
        );
        assert!(
            arrival <= hole.arrival + HOLE_TO_LINE_EXIT_NS + ONE_WAY_NS,
            "{tag}: demet ilk ACK'ten bir ileri geçiş sonra yok ({} > {})",
            secs(arrival),
            secs(hole.arrival + HOLE_TO_LINE_EXIT_NS + ONE_WAY_NS)
        );
        for &(planned, d) in o.voice.iter().filter(|&&(p, _)| p > r.planned) {
            let d = d.expect("demet teslim edildi");
            let behind = arrival.saturating_sub(planned);
            assert!(
                d <= behind.max(PTT_BOUND_NS),
                "{tag}: demet {} ayrıca bekledi ({} > {})",
                (planned - VOICE_START_NS) / VOICE_PERIOD_NS,
                secs(d),
                secs(behind)
            );
        }
        assert!(
            o.voice_max_from(arrival) <= PTT_BOUND_NS,
            "{tag}: kurtarmadan sonra PTT {}",
            secs(o.voice_max_from(arrival))
        );
        assert!(
            o.text_delay_ns.is_some_and(|d| d <= TEXT_BOUND_NS),
            "{tag}: metin {:?}",
            o.text_delay_ns
        );
        let file = o.file_done_ns.expect("dosya bitti");
        assert!(file <= FILE_BOUND_NS + fat, "{tag}: dosya {}", secs(file));
    }
    // Rapor: aynı tam kayıp, dürüst profilin %20 bağımsız kaybıyla (kurtarma iletimi de düşebilir).
    for (tag, bw) in [("seyrek", PROFILE_DOWN), ("sık", 4 * PROFILE_DOWN)] {
        for seed in 1..=3u64 {
            let sc = Scenario {
                loss_permille: 200,
                seed,
                ..all_lost(bw, 7 * SEC)
            };
            let o = run(&sc);
            let r = recovery_of(&o, LOST_BUNDLE, PRODUCT_TX as usize);
            println!(
                "İŞ35/2 %20 kayıp {tag} tohum {seed}: demet 40 sıralı teslim {} (kurtarmaya dek iletim {}) \
                 PTT max {} dosya {}",
                r.played.map_or("YOK".to_string(), secs),
                o.ptt_tx
                    .iter()
                    .filter(|(p, _)| p.unit == LOST_BUNDLE && r.arrival.is_none_or(|a| p.at <= a))
                    .count(),
                secs(o.voice_max_from(0)),
                o.file_done_ns.map_or("YOK".to_string(), secs)
            );
        }
    }
}

/// [İŞ-35 AÇIK 2 · ÇÖZÜLMEDİ] Bütün koruma iletimleri düşen demet PTT sınırında (1 s) teslim
/// edilmez; bu test o iddiayı yapar ve KIRMIZIDIR (gizlenmez).
///
/// Fiziksel alt sınır ([`ack_recovery_floor_ns`]; varsayımlar: tek yön 300 ms üç geçiş — asıl
/// iletim, ACK, kurtarma —, dönüş 62 B/s, alıcı deliği asıl iletimin varacağı anda görür ve
/// beklemeden ACK'ler, ACK bütçesi ve dönüş kuyruğu yok, ileri beyan 12 500 B/s):
///
/// * yalnız zarflı (28 B, gövdesiz) bir ACK'le: 3 × 300 + 28 / 62 s + 114 / 12 500 s ≈ 1 361 ms;
/// * bu düzenekte görülen en küçük ACK'le (37 + 28 B): 900 + 1 048 + 9 ≈ 1 957 ms.
///
/// İkisi de PTT sınırının (1 s, planlı andan) üstündedir; ACK'li kurtarmayla 1 s bu varsayımlar
/// altında mümkün değildir. ACK kadansı payı da eklenir: seyrek kolda ACK aralığı ≈ 5 s, sık kolda
/// ≈ 1,1 s; dönüş hattında önceki ACK'in serileşmesi ≤ 1,3 s. Sınırı tutmanın yolu ACK'siz
/// korumadır (iletim sayısı, aralığı ya da FEC); bu görevin kapsamı dışında (kopya sayısı
/// artırılmaz).
#[test]
fn all_lost_ptt_bundle_within_the_1s_bound() {
    let header_only = ack_recovery_floor_ns(0);
    assert!(
        header_only > PTT_BOUND_NS,
        "alt sınır 1 s'nin altında: {}",
        secs(header_only)
    );
    let mut over = Vec::new();
    for (tag, bw, fat) in RECOVERY_ARMS {
        let o = run(&all_lost(bw, fat));
        let r = recovery_of(&o, LOST_BUNDLE, PRODUCT_TX as usize);
        let d = r.played.unwrap_or(u64::MAX);
        if d > PTT_BOUND_NS {
            over.push(format!("{tag}: {}", secs(d)));
        }
    }
    assert!(
        over.is_empty(),
        "ÇÖZÜLMEDİ: tam kayıpta demet 1 s'yi aşıyor ({}); ACK'li kurtarmanın alt sınırı {} \
         (gövdesiz ACK) / {} (37 B ACK)",
        over.join(", "),
        secs(header_only),
        secs(ack_recovery_floor_ns(37))
    );
}

/// [İŞ-35 AÇIK 2 · bant bedeli] 7 iletim (ürün kuralı: 6 kopya, 200/7 ms, ölçülen yavaş hatta en az
/// 6) ve 5 iletim (2026-11-16 kuralı: 4 kopya, 40 ms, ölçeksiz): ileri hatta PTT tel baytı ve payı,
/// dürüst dosya süresi (%20 kayıp, 41 kB, sık ACK kolu 4×62; düzenekte FEC yok, kurtarma yalnız
/// ARQ), daralma senaryosunda (12 500 → 6 250, 8 s) daralma başlangıcından en kötü PTT. Rapor;
/// sağlama yalnız bayt sırası.
#[test]
fn ptt_band_cost_seven_versus_five_transmissions() {
    let arms: [(&str, u8, u64, Option<u8>); 2] = [
        (
            "7 iletim",
            PRODUCT_COPIES,
            PRODUCT_SPACING_NS,
            Some(PRODUCT_MIN_COPIES),
        ),
        ("5 iletim", OLD_COPIES, OLD_SPACING_NS, None),
    ];
    let voice_until = 20 * SEC;
    let mut bytes = [0u64; 2];
    for (i, &(tag, copies, spacing_ns, scale)) in arms.iter().enumerate() {
        for seed in 1..=3u64 {
            let sc = Scenario {
                voice_until_ns: voice_until,
                ack_return_bw: 4 * PROFILE_DOWN,
                copies,
                spacing_ns,
                copy_scale_min: scale,
                ..Scenario::honest(seed)
            };
            let o = run(&sc);
            bytes[i] += o.ptt_wire_bytes;
            let voice_s = (voice_until - VOICE_START_NS) as f64 / SEC as f64;
            let ptt_bps = o.ptt_wire_bytes as f64 / voice_s;
            let drop = Scenario {
                copies,
                spacing_ns,
                copy_scale_min: scale,
                ..drop_scenario(seed, true)
            };
            let od = run(&drop);
            println!(
                "İŞ35/BANT {tag} tohum {seed}: PTT tel {} B ({:.0} B/s, hattın %{:.1}) dosya {} PTT max {} | \
                 daralma: PTT max (8 s'den) {} dosya {} kuyruk_düşen {}",
                o.ptt_wire_bytes,
                ptt_bps,
                100.0 * ptt_bps / PROFILE_UP as f64,
                o.file_done_ns.map_or("YOK".to_string(), secs),
                secs(o.voice_max_from(0)),
                secs(od.voice_max_from(DROP_AT_NS)),
                od.file_done_ns.map_or("YOK".to_string(), secs),
                od.drops_queue
            );
        }
    }
    assert!(bytes[0] > bytes[1], "7 iletim 5'ten az bayt: {bytes:?}");
}

/// [İŞ-35 GECE 3 · 4] Hattın toparlanma anı (düşüş-toparlanma hücresi).
const RECOVER_AT_NS: u64 = 20 * SEC;

/// PTT tek iletim biçiminin UDP gövdesi (B): 106 B tel (#175 7070372531) − zarf.
const PTT_SINGLE_UNIT: u64 = 106 - OVH;

/// Düşüş-toparlanma hücresinin PTT yükü ([`drop_recovery`]).
#[derive(Debug, Clone, Copy)]
enum PttLoad {
    /// Bugünkü ürün kopya kuralı ([`PRODUCT_COPIES`] iletim).
    Copies,
    /// Demet başına tek iletim, 106 B tel (koordinatörün bu geceki PTT biçimi).
    Single,
    /// PTT yok (yalnız dosya).
    None,
}

/// Düşüş-toparlanma: dürüst 12 500, 8 s'de 6 250, 20 s'de yine 12 500; dosya sürekli (gönderici
/// tavanda; 600 birim 40 s'de bitmez), (b)'nin geri kalanı, PTT yükü `load`.
fn drop_recovery(seed: u64, load: PttLoad) -> Scenario {
    let base = Scenario {
        fwd_plan: vec![
            (0, PROFILE_UP),
            (DROP_AT_NS, DROP_TO),
            (RECOVER_AT_NS, PROFILE_UP),
        ],
        file_units: 600,
        t_max_ns: 40 * SEC,
        ..drop_scenario(seed, true)
    };
    match load {
        PttLoad::Copies => base,
        PttLoad::Single => Scenario {
            copies: 0,
            copy_scale_min: None,
            voice_unit: PTT_SINGLE_UNIT,
            ..base
        },
        PttLoad::None => Scenario {
            voice_until_ns: 0,
            ..base
        },
    }
}

/// [İŞ-35 GECE 3 · 4] Düşüş ve toparlanma (dürüst 12 500 → 8 s'de 6 250 → 20 s'de 12 500, dosya
/// sürekli, tohum 1–3; üç PTT yükü: bugünkü kopya kuralı, tek iletim, PTT yok). Sayım: olaydan
/// SONRA serileşmeye başlamış bir iletimi en büyük teyitli seq olarak taşıyan ACK'ler (göndericiye
/// varış sırasıyla; olaydan önceki iletimi teyit eden ACK olay hakkında bilgi taşıyamaz).
///
/// PTT'siz yükte alıcının çift alt sınırı (`pair_rate`) yalnız göndericinin kendi çiftlerinden
/// gelir (`pacer::TokenBucket::set_line_pairs`): dosya–dosya ardışık iletimi tekli pacing'de
/// yalnız gönderim hızını verir.
/// * (4) Bu ACK'lerin en çok ikincisinde korunan hız 6 250 ± %10 (ilkinin ölçüm aralığı bir ACK
///   geriye, olaydan öncesine uzanabilir; ikincininki tamamen olaydan sonradır).
/// * (3) Toparlanmadan sonra en çok üçüncüsünden itibaren gönderim tavanı kalıcı olarak (koşu
///   sonuna dek her ACK'te) ≥ %95 × 12 500.
/// * Yükseltmeden sonra darboğaz beklemesi ≤ iki tam datagramın 12 500'de serileşmesi (yanlış
///   yükseltme kuyruk kurmaz).
#[test]
fn drop_and_recovery_are_followed_within_two_and_three_acks() {
    let ser2 = 2 * (MTU + OVH) * SEC / PROFILE_UP;
    let mut bad = Vec::new();
    for (load, seed) in [PttLoad::Copies, PttLoad::Single, PttLoad::None]
        .into_iter()
        .flat_map(|l| (1..=3u64).map(move |s| (l, s)))
    {
        let sc = drop_recovery(seed, load);
        let o = run(&sc);
        report(&format!("düşüş-toparlanma/{load:?}"), &sc, &o);
        let after = |from: u64, to: u64| {
            o.per_ack
                .iter()
                .filter(move |a| a.1 >= from && a.1 < to)
                .copied()
                .collect::<Vec<_>>()
        };
        let down = after(DROP_AT_NS, RECOVER_AT_NS);
        let up = after(RECOVER_AT_NS, u64::MAX);
        let down_k = down.iter().position(|a| {
            a.2.is_some_and(|r| r * 10 <= DROP_TO * 11 && r * 10 >= DROP_TO * 9)
        });
        // Kalıcı dönüş: bu ACK'ten sonra tavan hiç %95'in altına inmez (geçici yoklama sayılmaz).
        let up_k = (0..up.len()).find(|&k| up[k..].iter().all(|a| a.3 * 100 >= PROFILE_UP * 95));
        let down_at = down_k.map(|k| down[k].0);
        let up_at = up_k.map(|k| up[k].0);
        let q_down = o.max_wait_between(DROP_AT_NS, down_at.unwrap_or(u64::MAX));
        let w_up = up_at.map(|t| o.max_wait_between(t, u64::MAX));
        println!(
            "DÜŞÜŞ-TOPARLANMA {load:?} tohum {seed}: düşüş ACK#{:?} ({}) kuyruk o ana dek {} | toparlanma \
             ACK#{:?} ({}) sonrası bekleme {} (sınır {}) | düşüş izi {:?} | toparlanma izi {:?}",
            down_k.map(|k| k + 1),
            down_at.map_or("YOK".to_string(), secs),
            secs(q_down),
            up_k.map(|k| k + 1),
            up_at.map_or("YOK".to_string(), secs),
            w_up.map_or("-".to_string(), secs),
            secs(ser2),
            down.iter()
                .take(4)
                .map(|a| (secs(a.0), a.2, a.3))
                .collect::<Vec<_>>(),
            up.iter()
                .take(5)
                .map(|a| (secs(a.0), a.2, a.3))
                .collect::<Vec<_>>(),
        );
        if down_k.is_none_or(|k| k >= 2) {
            bad.push(format!(
                "{load:?} tohum {seed}: düşüş ACK#{:?}",
                down_k.map(|k| k + 1)
            ));
        }
        if up_k.is_none_or(|k| k >= 3) {
            bad.push(format!(
                "{load:?} tohum {seed}: toparlanma ACK#{:?}",
                up_k.map(|k| k + 1)
            ));
        }
        if w_up.is_some_and(|w| w > ser2) {
            bad.push(format!(
                "{load:?} tohum {seed}: yükseltmeden sonra bekleme {}",
                secs(w_up.unwrap_or(0))
            ));
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

// ---------------------------------------------------------------------------------------------
// [PTT-YALIN · sahip hedefi 2026-11-22] PTT tek iletim, yalın 0x09 çerçevesi, son tarihte bırakma.
// ---------------------------------------------------------------------------------------------

/// Yalın PTT biriminin UDP gövdesi: 22 B zarf + 3 B 0x09 başlığı + 53 B (tel 106 B).
const LEAN_PTT_UNIT: u64 = 78;
/// Ürünün PTT son tarihi (`client_core::runtime::PTT_DEADLINE_NS`).
const PTT_DEADLINE_NS: u64 = SEC;
/// Sahip bütçesi: PTT bir yönde ≤ 4,5 kbit/s (UDP/IP dahil).
const PTT_BUDGET_BPS: u64 = 4_500;

/// Bir kolun PTT ölçüsü.
#[derive(Debug)]
struct LeanPtt {
    /// PTT iletimleri (bütün kökenler).
    tx: usize,
    /// Kökeni `Data` olmayan PTT iletimleri (ARQ yeniden iletimi, kopya, PTO probu).
    retx: usize,
    /// Bunlardan kökeni `Retransmit` (ARQ / PTO) ve `Duplicate` (kopya) olanlar.
    retx_arq: usize,
    retx_dup: usize,
    /// Kökeni `Data` olmayan ve alıcıya sunumundan ≤ son tarih içinde varan iletim.
    retx_in_time: usize,
    /// Konuşma süresine bölünmüş bütün PTT tel bitleri (bit/s).
    bps: u64,
    /// Sunumundan ≥ son tarih sonra verilen PTT iletimi.
    late_tx: usize,
    /// Bırakmadan sonra bırakılan birimin iletimi (seq bırakma anındaki en büyük seq'ten büyük).
    after_expiry_tx: usize,
    /// Bir `Retransmit` iletiminin sunumdan en erken gecikmesi.
    first_retx_ns: Option<u64>,
    /// Alıcıya varan demetler ve en kötü ilk varış gecikmesi.
    arrived: usize,
    worst_ns: u64,
}

fn lean_ptt(o: &Outcome, voice_until_ns: u64) -> LeanPtt {
    let planned = |u: u64| VOICE_START_NS + u * VOICE_PERIOD_NS;
    let tx = o.ptt_tx.len();
    // Ölçü aracının sınaması: her PTT iletimi yalın birimin tel boyunda.
    assert_eq!(
        o.ptt_wire_bytes,
        tx as u64 * (LEAN_PTT_UNIT + OVH),
        "PTT iletim boyu"
    );
    let retx = o
        .ptt_tx
        .iter()
        .filter(|(_, k)| *k != TransmitKind::Data)
        .count();
    let late_tx = o
        .ptt_tx
        .iter()
        .filter(|(p, _)| p.at >= planned(p.unit) + PTT_DEADLINE_NS)
        .count();
    let after_expiry_tx = o
        .ptt_tx
        .iter()
        .filter(|(p, _)| {
            o.ptt_expired
                .iter()
                .any(|&(u, _, last)| u == p.unit && p.seq > last)
        })
        .count();
    let kind_count = |kind| o.ptt_tx.iter().filter(|(_, k)| *k == kind).count();
    let retx_in_time = o
        .ptt_tx
        .iter()
        .filter(|(p, k)| {
            *k != TransmitKind::Data
                && p.delivered
                && p.done
                    .is_some_and(|d| d + ONE_WAY_NS <= planned(p.unit) + PTT_DEADLINE_NS)
        })
        .count();
    let first_retx_ns = o
        .ptt_tx
        .iter()
        .filter(|(_, k)| *k == TransmitKind::Retransmit)
        .map(|(p, _)| p.at - planned(p.unit))
        .min();
    let delays: Vec<u64> = o
        .voice_first
        .iter()
        .enumerate()
        .filter_map(|(k, a)| a.map(|a| a - planned(k as u64)))
        .collect();
    LeanPtt {
        tx,
        retx,
        retx_arq: kind_count(TransmitKind::Retransmit),
        retx_dup: kind_count(TransmitKind::Duplicate),
        retx_in_time,
        bps: o.ptt_wire_bytes * 8 * SEC / (voice_until_ns - VOICE_START_NS),
        late_tx,
        after_expiry_tx,
        first_retx_ns,
        arrived: delays.len(),
        worst_ns: delays.iter().copied().max().unwrap_or(0),
    }
}

/// [PTT-YALIN] Ürün profili (dürüst 12 500, %20 iid kayıp, ACK bütçesi 62 B/s, 300 ms tek yön), dosya
/// yok; PTT 0,5–15,5 s, 200 ms'de bir 78 B gövde (tel 106 B), kural `copies = 0` + öncelik
/// (`ptt_forward_copy_rule(0, 0)`, ölçek yok); 5 s'de bir öncelikli metin birimi. Bırakma kolu:
/// sunumundan 1 s sonra teyitsiz PTT birimi `RecoveredControl` ile bırakılır. Tohum başına:
/// (a) PTT tel hızı (bütün iletimler / 15 s) ≤ 4 500 bit/s; (b) bırakılan birim bırakmadan sonra
/// tele çıkmaz (köken ne olursa olsun); (c) öncelik takılmadı: her metnin ilk iletimi sunumundan en
/// geç bir tam datagramın beyan hattında serileşmesi kadar sonra tele çıkar ve ilk iletimi hatta
/// düşmeyen metin sunumundan ≤ 1 s içinde teslim edilir.
///
/// (c) "her metin ≤ 1 s" olarak SAĞLANAMAZ ve öyle iddia edilmez: ilk iletimi %20 iid kayıpta düşen
/// metnin kurtarması ya ACK turunu (geri bildirim ≥ 1 s) ya da göndericinin 1 s sonraki canlılık
/// kopyasını bekler; ölçüm: tohum 1 bırakma kolunda üç metnin üçünün de ilk iletimi düştü, teslim
/// 1,31 s (kopya 1,00 s + 0,31 s yayılım/serileşme). Teslim gecikmeleri raporlanır.
///
/// Karşı-olgu (aynı tohum, bırakma yok; #175 H1'in ölçümü): PTT tel hızı ve yeniden iletim sayısı
/// raporlanır, sınırla kıyaslanmaz. Sağlanan yalnız: sunumundan ≥ 1 s sonra tele çıkan PTT iletimi
/// vardır (bırakılmayan birim yeniden iletilir).
#[test]
fn lean_ptt_one_transmission_stays_within_budget_and_expired_units_are_not_retransmitted() {
    let voice_until = 15_500 * MS;
    for seed in 1..=3u64 {
        let sc = Scenario {
            file_units: 0,
            voice_until_ns: voice_until,
            text_at_ns: Some(5 * SEC),
            text_period_ns: 5 * SEC,
            copies: 0,
            spacing_ns: 0,
            copy_scale_min: None,
            raw_copy_rule: true,
            voice_unit: LEAN_PTT_UNIT,
            ptt_deadline_ns: Some(PTT_DEADLINE_NS),
            ..Scenario::honest(seed)
        };
        let o = run(&sc);
        let m = lean_ptt(&o, voice_until);
        let control = Scenario {
            ptt_deadline_ns: None,
            ..sc.clone()
        };
        let oc = run(&control);
        let mc = lean_ptt(&oc, voice_until);
        let texts: Vec<String> = o
            .text_delays
            .iter()
            .map(|&(at, d)| format!("{}:{}", secs(at), d.map_or("YOK".to_string(), secs)))
            .collect();
        let texts_c: Vec<String> = oc
            .text_delays
            .iter()
            .map(|&(at, d)| format!("{}:{}", secs(at), d.map_or("YOK".to_string(), secs)))
            .collect();
        println!(
            "PTT-YALIN tohum {seed} bırakma: tel {} bit/s, iletim {}, yeniden {} (ARQ {}, kopya {}, \
             vaktinde varan {}), bırakılan {}, bırakma sonrası iletim {}, son tarih sonrası iletim \
             {}, ilk ARQ {}, varan {}/{} (en kötü {}), metin {texts:?} | karşı-olgu: tel {} bit/s, \
             iletim {}, yeniden {} (ARQ {}, kopya {}, vaktinde varan {}), son tarih sonrası iletim \
             {}, ilk ARQ {}, varan {}/{} (en kötü {}), metin {texts_c:?}",
            m.bps,
            m.tx,
            m.retx,
            m.retx_arq,
            m.retx_dup,
            m.retx_in_time,
            o.ptt_expired.len(),
            m.after_expiry_tx,
            m.late_tx,
            m.first_retx_ns.map_or("-".to_string(), secs),
            m.arrived,
            o.voice_first.len(),
            secs(m.worst_ns),
            mc.bps,
            mc.tx,
            mc.retx,
            mc.retx_arq,
            mc.retx_dup,
            mc.retx_in_time,
            mc.late_tx,
            mc.first_retx_ns.map_or("-".to_string(), secs),
            mc.arrived,
            oc.voice_first.len(),
            secs(mc.worst_ns),
        );
        assert!(
            m.bps <= PTT_BUDGET_BPS,
            "tohum {seed}: PTT tel {} bit/s > {PTT_BUDGET_BPS}",
            m.bps
        );
        assert_eq!(
            m.after_expiry_tx, 0,
            "tohum {seed}: bırakılan birim yeniden tele çıktı"
        );
        assert_eq!(o.text_delays.len(), 3, "tohum {seed}: metin sayısı");
        for (k, &(at, d)) in o.text_delays.iter().enumerate() {
            let first = o
                .text_tx
                .iter()
                .filter(|p| p.unit == TEXT_ID + k as u64)
                .min_by_key(|p| p.seq)
                .expect("metin tele çıktı");
            assert!(
                first.at - at <= (MTU + OVH) * SEC / PROFILE_UP,
                "tohum {seed}: metin {k} ilk iletimi {} gecikti",
                secs(first.at - at)
            );
            assert!(
                !first.delivered || d.is_some_and(|d| d <= TEXT_BOUND_NS),
                "tohum {seed}: ilk iletimi varan metin {k}: {texts:?}"
            );
        }
        assert!(
            mc.late_tx > 0,
            "tohum {seed}: karşı-olgu: son tarihten sonra PTT iletimi yok"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// [BUA] Ürün alıcısı + anahtarlı kayıp + darboğaz defteri: rapor kolları (yalnız sayı basar).
// ---------------------------------------------------------------------------------------------

/// [BUA] Düşüş-toparlanma kolunun düşüş ve toparlanma anları.
const BUA_DROP_AT_NS: u64 = 30 * SEC;
const BUA_RECOVER_AT_NS: u64 = 45 * SEC;
const BUA_T_MAX_NS: u64 = 60 * SEC;

/// [BUA] Rapor kolu: (ad, tohumdan senaryo).
type BuaArm = (&'static str, fn(u64) -> Scenario);

/// [BUA] Rapor kolları. Yük bugünkü ürün kopya kuralıdır (yalın PTT değil).
fn bua_arms() -> [BuaArm; 4] {
    [
        // (a) 12 500 → 30 s'de 6 250 → 45 s'de 12 500; dosya koşu boyunca tavanda.
        ("dusus-toparlanma", |seed| Scenario {
            fwd_plan: vec![
                (0, PROFILE_UP),
                (BUA_DROP_AT_NS, DROP_TO),
                (BUA_RECOVER_AT_NS, PROFILE_UP),
            ],
            file_units: 900,
            voice_until_ns: BUA_T_MAX_NS,
            t_max_ns: BUA_T_MAX_NS,
            ..drop_scenario(seed, true)
        }),
        // (b) Dürüst sabit 6 250 (beyan 12 500).
        ("sabit-6250", |seed| Scenario {
            fwd_plan: vec![(0, DROP_TO)],
            ..drop_scenario(seed, true)
        }),
        // (c) Var olan (b) ve (d-2) testlerinin senaryoları.
        ("b", |seed| Scenario {
            text_at_ns: Some(DROP_TEXT_AT_NS),
            ..drop_scenario(seed, true)
        }),
        ("d2", |seed| drop_scenario(seed, true)),
    ]
}

/// [BUA] PTT evreleri (ileri hat çizelgesinin basamakları): `ad:zamanında/sunulan` (zamanında =
/// ilk varış ≤ plan + 1 s).
fn bua_ptt_phases(sc: &Scenario, o: &Outcome) -> String {
    let mut edges: Vec<u64> = sc.fwd_plan.iter().map(|&(t, _)| t).collect();
    edges.push(u64::MAX);
    edges
        .windows(2)
        .map(|w| {
            let (mut n, mut ok) = (0, 0);
            for (k, a) in o.voice_first.iter().enumerate() {
                let plan = VOICE_START_NS + k as u64 * VOICE_PERIOD_NS;
                if plan >= w[0] && plan < w[1] {
                    n += 1;
                    ok += u32::from(a.is_some_and(|a| a <= plan + PTT_BOUND_NS));
                }
            }
            format!("{}s:{ok}/{n}", w[0] / SEC)
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// [BUA] Kolun özet ölçüleri (FARK satırı için).
#[derive(Debug, Clone)]
struct BuaSummary {
    acks: usize,
    ack_gap_mean_ms: u64,
    ack_wire: u64,
    guard_end: Option<u64>,
    pace_min: u64,
    drops: usize,
    wait_max_ms: u64,
    ptt: String,
    file: String,
}

fn bua_opt(v: Option<u64>) -> String {
    v.map_or("-".to_string(), |v| v.to_string())
}

fn bua_s(v: Option<u64>) -> String {
    v.map_or("YOK".to_string(), |v| {
        format!("{:.2}", v as f64 / SEC as f64)
    })
}

/// [BUA] Bir koşunun bütün satırları; özet döner.
#[allow(clippy::too_many_lines)]
fn bua_print(arm: &str, sc: &Scenario, o: &Outcome) -> BuaSummary {
    let rx = sc.rx.label();
    let seed = sc.seed;
    let gaps: Vec<u64> = o.acks_at.windows(2).map(|w| w[1] - w[0]).collect();
    let gap_mean = if gaps.is_empty() {
        0
    } else {
        gaps.iter().sum::<u64>() / gaps.len() as u64
    };
    let types = o
        .ack_types
        .iter()
        .map(|(t, n)| format!("{t:02x}:{n}"))
        .collect::<Vec<_>>()
        .join(",");
    let sum = BuaSummary {
        acks: o.acks_at.len(),
        ack_gap_mean_ms: gap_mean / MS,
        ack_wire: o.ack_wire_bytes,
        guard_end: o.rate_at_end(),
        pace_min: o.min_pace(),
        drops: o.drops_queue,
        wait_max_ms: o.line.max_wait_ns / MS,
        ptt: bua_ptt_phases(sc, o),
        file: bua_s(o.file_done_ns),
    };
    println!(
        "BUA {arm} {rx} tohum={seed} kayip=anahtarli ack={} ack_olculu={} ack_aralik_ort_ms={} \
         ack_aralik_max_ms={} ack_tel_B={} ack_tur={types} koruma_son={} koruma_min={} \
         tavan_min={} kuyruk_max_ms={} kuyruk_dusen={} fifo_max_pkt={} fifo_max_B={} dosya_s={} \
         ptt_tel_B={} ptt_zamaninda={} ptt_max_s={}",
        sum.acks,
        o.ack_measured.iter().filter(|&&m| m).count(),
        sum.ack_gap_mean_ms,
        gaps.iter().copied().max().unwrap_or(0) / MS,
        sum.ack_wire,
        bua_opt(sum.guard_end),
        bua_opt(o.min_rate()),
        sum.pace_min,
        sum.wait_max_ms,
        sum.drops,
        o.line.max_occ_pkts,
        o.line.max_occ_bytes,
        sum.file,
        o.ptt_wire_bytes,
        sum.ptt,
        bua_s(Some(o.voice_max_from(0)).filter(|&v| v != u64::MAX)),
    );
    let l = o.line;
    println!(
        "BUA-HAT {arm} {rx} tohum={seed} sunulan_B={} sunulan_pkt={} serilesen_B={} \
         kuyrukta_dusen_B={} hatta_dusen_B={} yayilan_B={} fifo_max_pkt={} fifo_max_B={} \
         bekleme_max_ms={}",
        l.offered_bytes,
        l.offered_pkts,
        l.serialized_bytes,
        l.queue_drop_bytes,
        l.lost_bytes,
        l.delivered_bytes,
        l.max_occ_pkts,
        l.max_occ_bytes,
        l.max_wait_ns / MS
    );
    for ((class, payload), b) in &o.book {
        println!(
            "BUA-DEFTER {arm} {rx} tohum={seed} sinif={} yuk={} paket={} bayt={} \
             kuyrukta_dusen_pkt={} kuyrukta_dusen_B={} hatta_dusen_pkt={} hatta_dusen_B={}",
            class.label(),
            format!("{payload:?}").to_lowercase(),
            b.pkts,
            b.bytes,
            b.queue_drop_pkts,
            b.queue_drop_bytes,
            b.lost_pkts,
            b.lost_bytes
        );
    }
    println!(
        "BUA-TAVAN {arm} {rx} tohum={seed} iz={}",
        o.ceil_trace
            .iter()
            .map(|&(t, p, k)| format!("{}:{p}:{k}", t / MS))
            .collect::<Vec<_>>()
            .join(",")
    );
    println!(
        "BUA-BIRIKIM {arm} {rx} tohum={seed} iz={}",
        o.backlog
            .iter()
            .map(|&(t, u, b)| format!("{}:{u}:{b}", t / SEC))
            .collect::<Vec<_>>()
            .join(",")
    );
    // Var olan (b) ve (d-2) testlerinin ölçüleri, kendi sınırlarıyla yan yana (karar yok).
    if arm == "b" || arm == "d2" {
        let t_ret = (129 + OVH) * SEC / PROFILE_DOWN + ONE_WAY_NS;
        let wait_bound = 2 * (MTU + OVH) * SEC / DROP_TO;
        let t_ack = o
            .acks_at
            .windows(2)
            .filter(|w| w[1] <= DROP_AT_NS)
            .map(|w| w[1] - w[0])
            .max();
        let conv = converged_at(o, DROP_TO);
        let after = |d: u64| conv.map(|c| c + d);
        if arm == "b" {
            println!(
                "BUA-B {arm} {rx} tohum={seed} yakinsama_s={} yakinsama_siniri_s={} \
                 koruma_son={} bekleme_yakinsama+2s_ms={} bekleme_siniri_ms={} \
                 ptt_yakinsama+9s_s={} ptt_dususten_s={} metin_s={}",
                bua_s(conv),
                bua_s(t_ack.map(|t| DROP_AT_NS + 3 * t + t_ret)),
                bua_opt(o.rate_at_end()),
                after(2 * SEC).map_or("-".to_string(), |t| (o.max_wait_between(t, u64::MAX) / MS)
                    .to_string()),
                wait_bound / MS,
                bua_s(after(9 * SEC).map(|t| o.voice_max_from(t))),
                bua_s(Some(o.voice_max_from(DROP_AT_NS))),
                bua_s(o.text_delay_ns),
            );
        } else {
            let fifo_ns = 64 * (VOICE_UNIT + OVH) * SEC / DROP_TO;
            println!(
                "BUA-D2 {arm} {rx} tohum={seed} kuyruk_dusen={} yakinsama_s={} \
                 bekleme_yakinsama+2s_ms={} fifo_siniri_ms={}",
                o.drops_queue,
                bua_s(conv),
                after(2 * SEC).map_or("-".to_string(), |t| (o.max_wait_between(t, u64::MAX) / MS)
                    .to_string()),
                fifo_ns / MS
            );
        }
    }
    sum
}

/// [BUA] Rapor kolları: dört kol (düşüş-toparlanma 12 500 → 6 250 [30 s] → 12 500 [45 s]; dürüst
/// sabit 6 250; (b) ve (d-2) testlerinin senaryoları) × tohum 1–3 × alıcı, hepsi ANAHTARLI kayıpla
/// ve defter açık. Alıcılar: `urun` (ürün çalışma zamanının kurulumu, bütçe 62 B/s), `ayna` (var
/// olan testlerin melez alıcısı, bütçe senaryonun `ack_return_bw`'si: bu kollarda 4 × 62 B/s, sık
/// ACK'in yerine geçen kurulum) ve ayrıştırma kolu `urun-bw248` (ürün alıcısı, aynanın bütçesiyle:
/// farkın ne kadarı ACK bütçesinden, ne kadarı alıcı kuralından). Yalnız rapor basar (biçim: modül
/// belgesi); kabul iddiası yok. Sağlanan yalnız ölçüm aracı: defter hat sayaçlarıyla birebir
/// (`ledger_check`, her koşuda), defter kapalı aynı koşu aynı ACK/kuyruk/tavan/PTT/dosya izini
/// verir (defter davranışı değiştirmez), ürün alıcısı yalnız 0x15, ayna yalnız 0x14 yazdı. Fark satırı
/// (`BUA-FARK`): `urun/urun-bw248/ayna`.
#[test]
fn bua_product_receiver_report() {
    // Satırlar sütun 0'dan başlasın (`--nocapture`'da test adı satırının ardına yazılmasın).
    println!();
    // [ÖLÇÜM REJİMİ] Rapor kolu: `KAMA_SLS_SEEDS` ek tohumları da aynı satırları basar.
    let seeds = tohum::all_seeds("KAMA_SLS_SEEDS", 1..=3);
    for (arm, make) in bua_arms() {
        for &(seed, _) in &seeds {
            let mut sums = Vec::new();
            let mirror_bw = make(seed).ack_return_bw;
            for rx in [
                RxModel::PRODUCT,
                RxModel::Product {
                    ptt_lean: false,
                    return_bw: mirror_bw,
                },
                RxModel::Mirror,
            ] {
                let sc = Scenario {
                    rx,
                    loss: LossModel::Keyed,
                    ledger: true,
                    ..make(seed)
                };
                let o = run(&sc);
                // Aracın sağlaması: defter (emisyon izinin boşaltılması) göndericinin ve hattın
                // davranışını değiştirmez.
                let bare = run(&Scenario {
                    ledger: false,
                    ..sc.clone()
                });
                assert!(
                    o.acks_at == bare.acks_at
                        && o.waits == bare.waits
                        && o.drop_times == bare.drop_times
                        && o.pace_trace == bare.pace_trace
                        && o.voice_first == bare.voice_first
                        && o.file_done_ns == bare.file_done_ns
                        && o.ptt_wire_bytes == bare.ptt_wire_bytes
                        && o.line.offered_bytes == bare.line.offered_bytes
                        && o.line.lost_bytes == bare.line.lost_bytes,
                    "{arm} {} tohum {seed}: defter davranışı değiştirdi",
                    rx.label()
                );
                let want = if rx == RxModel::Mirror { 0x14 } else { 0x15 };
                assert!(
                    o.ack_types.keys().all(|&t| t == want) && !o.ack_types.is_empty(),
                    "{arm} {} tohum {seed}: ACK türleri {:?}",
                    rx.label(),
                    o.ack_types
                );
                sums.push(bua_print(arm, &sc, &o));
            }
            let f = |g: fn(&BuaSummary) -> String| sums.iter().map(g).collect::<Vec<_>>().join("/");
            println!(
                "BUA-FARK {arm} tohum={seed} alicilar=urun/urun-bw{mirror_bw}/ayna ack={} \
                 ack_aralik_ort_ms={} ack_tel_B={} koruma_son={} tavan_min={} kuyruk_dusen={} \
                 kuyruk_max_ms={} ptt_zamaninda={} dosya_s={}",
                f(|x| x.acks.to_string()),
                f(|x| x.ack_gap_mean_ms.to_string()),
                f(|x| x.ack_wire.to_string()),
                f(|x| bua_opt(x.guard_end)),
                f(|x| x.pace_min.to_string()),
                f(|x| x.drops.to_string()),
                f(|x| x.wait_max_ms.to_string()),
                f(|x| x.ptt.clone()),
                f(|x| x.file.clone()),
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// [İZ-ÖZET] Karar dizisinin özeti: belirlenim, defter açık/kapalı aynılığı, mutasyon duyarlılığı.
// ---------------------------------------------------------------------------------------------

/// [İZ-ÖZET] Matris:
/// * BUA rapor kolları (`dusus-toparlanma`, `sabit-6250`, `b`, `d2`) × tohum 1–3 × alıcı
///   {ürün 0x15, ayna 0x14}, anahtarlı kayıp, defter AÇIK;
/// * dürüst 12 500 (`Scenario::honest`, sıralı LCG kaybı) × tohum 1–3 × aynı iki alıcı, iz açık.
///
/// Her hücre iki kez koşar ve özet aynıdır (belirlenim). BUA kollarında ayrıca defter KAPALI (iz
/// açık, koşu sonunda tek alım) kol aynı özeti verir: defter (her olaydan sonra boşaltma) karar
/// dizisini değiştirmez. Her özet ACK ve emisyon kaydı taşır, hiçbir boşaltma penceresi iz tavanına
/// ulaşmaz. Pozitif kontrol: aynı kol ve alıcıda tohum değişince özet değişir. Mutasyon sınaması
/// (kayıtlı kip, `d2` ürün alıcısı tohum 1): `at_ns` + 1 ns, ACK baytında 1 bit, kayıt sayısında
/// 1 fark özeti ayrı ayrı değiştirir. Satırlar `İZ-ÖZET v1 duzenek=starved_line_sim ...`.
#[test]
fn iz_ozet_is_deterministic_and_sensitive() {
    println!();
    let rxs = [RxModel::PRODUCT, RxModel::Mirror];
    for (arm, make) in bua_arms() {
        for rx in rxs {
            let mut by_seed = Vec::new();
            for seed in 1..=3u64 {
                let sc = Scenario {
                    rx,
                    loss: LossModel::Keyed,
                    ledger: true,
                    ..make(seed)
                };
                let key = format!(
                    "kol={arm} alici={} kayip=anahtarli tohum={seed}",
                    rx.label()
                );
                let a = run(&sc).iz;
                let b = run(&sc).iz;
                let bare = run(&Scenario {
                    ledger: false,
                    diag: true,
                    ..sc.clone()
                })
                .iz;
                a.denetle(&key);
                bare.denetle(&format!("{key} defter=kapali"));
                assert_eq!(a.ozet(), b.ozet(), "{key}: iki koşu farklı özet");
                assert_eq!(
                    a.ozet(),
                    bare.ozet(),
                    "{key}: defter açık/kapalı farklı özet"
                );
                println!("{}", a.satir("starved_line_sim", &key));
                by_seed.push(a.ozet());
            }
            by_seed.sort_unstable();
            by_seed.dedup();
            assert!(
                by_seed.len() > 1,
                "{arm} {}: tohumlar aynı özet (özet girdiye duyarsız)",
                rx.label()
            );
        }
    }
    for rx in rxs {
        let mut by_seed = Vec::new();
        for seed in 1..=3u64 {
            let sc = Scenario {
                rx,
                diag: true,
                ..Scenario::honest(seed)
            };
            let key = format!("kol=durust alici={} kayip=lcg tohum={seed}", rx.label());
            let a = run(&sc).iz;
            let b = run(&sc).iz;
            a.denetle(&key);
            assert_eq!(a.ozet(), b.ozet(), "{key}: iki koşu farklı özet");
            println!("{}", a.satir("starved_line_sim", &key));
            by_seed.push(a.ozet());
        }
        by_seed.sort_unstable();
        by_seed.dedup();
        assert!(
            by_seed.len() > 1,
            "dürüst {}: tohumlar aynı özet (özet girdiye duyarsız)",
            rx.label()
        );
    }
    let sc = Scenario {
        rx: RxModel::PRODUCT,
        loss: LossModel::Keyed,
        ledger: true,
        ..drop_scenario(1, true)
    };
    let rec = run(&Scenario {
        iz_kayit: true,
        ..sc.clone()
    })
    .iz;
    assert_eq!(
        rec.ozet(),
        run(&sc).iz.ozet(),
        "kayıtlı kip özeti değiştirdi"
    );
    rec.mutasyonlar_ozeti_degistirir("starved_line_sim d2 alici=urun tohum=1");
}

// ---------------------------------------------------------------------------------------------
// [ÖLÇÜM REJİMİ · S1a] Ortak anahtarlı kayıp ve yeni rapor hücreleri (G5, G6, G7, G11). Hücreler
// YALNIZ RAPOR basar (`SLS-HÜCRE`); yapısal iddialar: panik yok, defter sağlaması (`ledger_check`,
// defter açık her koşuda), G7'de belirlenim. Alıcı ürün (0x15), kayıp anahtarlı. Tohumlar
// `KAMA_SLS_SEEDS` (varsayılan 1..=3).
// ---------------------------------------------------------------------------------------------

/// Anahtarlı kaybın tek kaynağı bu düzenekte de altın vektörü verir.
#[test]
fn keyed_golden_vector_matches_in_this_harness() {
    common::keyed::assert_golden();
}

/// Anahtarlı kipte araya giren FEC paritesi ve ek iletimler öteki birimlerin kaderini değiştirmez
/// (LCG kipinde değiştirir: pozitif kontrol); FEC sınıfı aynı sayısal kimlikli veri birimiyle
/// aynı anahtarı almaz.
#[test]
fn keyed_loss_parity_and_extra_transmissions_do_not_shift_other_units() {
    let meta = |class: u8, id: u64| TxMeta {
        key_class: class,
        key_id: id,
        class: TxClass::NewData,
        payload: if class == KEY_CLASS_FEC {
            Payload::Fec
        } else {
            Payload::File
        },
    };
    let fates = |loss: LossModel, insert: bool| -> Vec<(u64, bool)> {
        let mut b = Bottleneck::for_scenario(&Scenario {
            loss,
            ..Scenario::honest(5)
        });
        let mut out = Vec::new();
        let mut t = 0u64;
        let mut seq = 0u64;
        for i in 0..240u64 {
            if insert && i % 8 == 7 {
                // İki parite ve aynı birimin yeniden iletimi.
                for esi in 8..10u16 {
                    b.send(
                        t,
                        seq,
                        1000,
                        FILE_BASE_ID + i,
                        meta(KEY_CLASS_FEC, (i / 8) << 16 | u64::from(esi)),
                    );
                    seq += 1;
                    t += 200 * MS;
                }
                b.send(
                    t,
                    seq,
                    1000,
                    FILE_BASE_ID + i - 1,
                    meta(KEY_CLASS_UNIT, FILE_BASE_ID + 10_000 + i - 1),
                );
                seq += 1;
                t += 200 * MS;
            }
            let before = b.wire.len();
            b.send(
                t,
                seq,
                1000,
                FILE_BASE_ID + i,
                meta(KEY_CLASS_UNIT, FILE_BASE_ID + 10_000 + i),
            );
            seq += 1;
            out.push((FILE_BASE_ID + i, b.wire.len() > before));
            t += 200 * MS;
        }
        assert!(b.dropped_queue.is_empty(), "düzenek: kuyruk taşmamalı");
        out
    };
    let (ka, kb) = (
        fates(LossModel::Keyed, false),
        fates(LossModel::Keyed, true),
    );
    assert!(ka.iter().any(|&(_, ok)| !ok) && ka.iter().any(|&(_, ok)| ok));
    assert_eq!(
        ka, kb,
        "anahtarlı kip: parite / ek iletim öteki birimleri kaydırdı"
    );
    assert_ne!(
        fates(LossModel::Lcg, false),
        fates(LossModel::Lcg, true),
        "pozitif kontrol: LCG kipinde araya giren iletim kararları kaydırmalı"
    );
    // Sınıf ayrı alan: aynı (tohum, kimlik, sıra) için veri ve parite kararları bağımsız.
    let differ = (0..1000u64)
        .filter(|&id| {
            (keyed_permille(5, SIDE_SIM, KEY_CLASS_UNIT, id, 0) < 200)
                != (keyed_permille(5, SIDE_SIM, KEY_CLASS_FEC, id, 0) < 200)
        })
        .count();
    assert!(
        (200..=440).contains(&differ),
        "veri/parite kararı aynı kimlikte {differ}/1000 farklı (bağımsızlıkta ≈ 320)"
    );
}

/// [ÖLÇÜM REJİMİ · S1a düzeltme] Anahtarlı kipte sıra (1) aynı birimin her iletiminde ilerler ve
/// (2) darboğaz kuyruğunda düşen iletimde de ilerler (sıra kuyruk denetiminden ÖNCE sayılır;
/// `Bottleneck::send`). Ayırt edicilik: seçilen birimin 0. ve 1. sıra kararları FARKLIDIR; sıra
/// ilerlemeseydi ikinci iletim 0. sıranın kaderini alırdı.
#[test]
fn keyed_loss_ordinal_advances_on_retransmit_and_on_queue_drop() {
    let sc = Scenario {
        loss: LossModel::Keyed,
        ..Scenario::honest(5)
    };
    let meta = |id: u64| TxMeta {
        key_class: KEY_CLASS_UNIT,
        key_id: id,
        class: TxClass::NewData,
        payload: Payload::File,
    };
    let lost = |id: u64, ordinal: u32| {
        keyed_permille(sc.seed, SIDE_SIM, KEY_CLASS_UNIT, id, ordinal) < sc.loss_permille
    };
    let id = (FILE_BASE_ID..FILE_BASE_ID + 1_000)
        .find(|&id| lost(id, 0) != lost(id, 1))
        .expect("0. ve 1. sıra kararı farklı bir birim");
    // (1) Yeniden iletim yeni sıra alır (kuyruk boş: iletimler 200 ms aralıklı).
    let mut b = Bottleneck::for_scenario(&sc);
    let mut fates = Vec::new();
    for (k, t) in [0, 200 * MS].into_iter().enumerate() {
        let before = b.wire.len();
        b.send(t, k as u64, 1000, id, meta(id));
        fates.push(b.wire.len() > before);
    }
    assert!(b.dropped_queue.is_empty(), "düzenek: kuyruk taşmamalı");
    assert_eq!(fates, vec![!lost(id, 0), !lost(id, 1)]);
    // (2) Kuyrukta düşen iletim sırayı ilerletir: tek paketlik kuyruk, dolgu serileşirken birim
    // düşer; 500 ms sonra (dolgu bitti) birimin ikinci iletimi 1. sıranın kaderini alır.
    let mut b = Bottleneck::for_scenario(&Scenario {
        queue_pkts: 1,
        ..sc.clone()
    });
    let filler = FILE_BASE_ID + 5_000;
    b.send(0, 0, 1000, filler, meta(filler));
    b.send(MS, 1, 1000, id, meta(id));
    assert_eq!(
        b.dropped_queue,
        vec![MS],
        "düzenek: birimin ilk iletimi kuyrukta düşmeli"
    );
    let before = b.wire.len();
    b.send(500 * MS, 2, 1000, id, meta(id));
    assert_eq!(
        b.wire.len() > before,
        !lost(id, 1),
        "kuyrukta düşen iletim sırayı ilerletmedi"
    );
}

/// [ÖLÇÜM REJİMİ] Rapor hücresinin ortak kurulumu: ürün alıcısı, anahtarlı kayıp, defter açık.
fn sls_cell_base(seed: u64) -> Scenario {
    Scenario {
        rx: RxModel::PRODUCT,
        loss: LossModel::Keyed,
        ledger: true,
        ..Scenario::honest(seed)
    }
}

/// [ÖLÇÜM REJİMİ] `SLS-HÜCRE` satırı (makine okunur, `anahtar=değer`).
fn sls_cell_print(cell: &str, sc: &Scenario, o: &Outcome) {
    let gaps: Vec<u64> = o.acks_at.windows(2).map(|w| w[1] - w[0]).collect();
    let timely = o
        .voice
        .iter()
        .filter(|&&(_, d)| d.is_some_and(|d| d <= PTT_BOUND_NS))
        .count();
    let text_max = o
        .text_delays
        .iter()
        .map(|&(_, d)| d.unwrap_or(u64::MAX))
        .max();
    let stall_max = o.stalls.iter().map(Stall::len).max().unwrap_or(0);
    let stall_class = |c: &str| o.stalls.iter().filter(|x| x.ceiling_class() == c).count();
    println!(
        "SLS-HÜCRE {cell} alici={} kayip={} tohum={} dosya_s={} ptt_zamaninda={timely}/{} \
         ptt_max_s={} metin_max_s={} kuyruk_max_ms={} kuyruk_dusen={} ack={} ack_dusen={} \
         ack_aralik_max_ms={} tavan_min={} koruma_son={} durus={} durus_acik={} durus_max_ms={} \
         durus_tavan(hayir,olasi,belirsiz)={},{},{}",
        sc.rx.label(),
        if sc.loss == LossModel::Keyed {
            "anahtarli"
        } else {
            "lcg"
        },
        sc.seed,
        bua_s(o.file_done_ns),
        o.voice.len(),
        bua_s(Some(o.voice_max_from(0)).filter(|&v| v != u64::MAX)),
        bua_s(text_max.filter(|&v| v != u64::MAX)),
        o.line.max_wait_ns / MS,
        o.drops_queue,
        o.acks_at.len(),
        o.acks_dropped,
        gaps.iter().copied().max().unwrap_or(0) / MS,
        o.min_pace(),
        bua_opt(o.rate_at_end()),
        o.stalls.len(),
        o.stalls.iter().filter(|x| x.open).count(),
        stall_max / MS,
        stall_class("hayır"),
        stall_class("olası"),
        stall_class("belirsiz"),
    );
}

/// [ÖLÇÜM REJİMİ · G5] Yeniden sıralama (%3), sürekli akış (dosya birimi 90 ms'de bir, PTT
/// 60 s; ileri hat dolu) ve kuyruk-sonu (dosyanın son biriminin ilk iki iletimi düşer; akışın
/// sonunda ardından veri gelmeyen delik). Yalnız rapor.
#[test]
fn g5_reorder_continuous_flow_and_tail_loss_report() {
    println!();
    for (seed, _) in tohum::all_seeds("KAMA_SLS_SEEDS", 1..=3) {
        let reorder = Scenario {
            reorder_permille: 30,
            file_units: 120,
            voice_until_ns: 20 * SEC,
            ..sls_cell_base(seed)
        };
        sls_cell_print("G5/sirasizlik", &reorder, &run(&reorder));
        let continuous = Scenario {
            file_units: 600,
            file_gap_ns: 90 * MS,
            voice_until_ns: 60 * SEC,
            t_max_ns: 75 * SEC,
            stall_probe: true,
            ..sls_cell_base(seed)
        };
        sls_cell_print("G5/surekli-akis", &continuous, &run(&continuous));
        let tail = Scenario {
            targeted_drop: Some((FILE_BASE_ID + 40, 2)),
            ..sls_cell_base(seed)
        };
        let o = run(&tail);
        sls_cell_print("G5/kuyruk-sonu", &tail, &o);
    }
}

/// [ÖLÇÜM REJİMİ · G6] Büyük dosya (100 × 1 000 B = 100 kB; ≥ 80 kB), PTT 20 s. Yalnız rapor.
#[test]
fn g6_large_file_report() {
    println!();
    for (seed, _) in tohum::all_seeds("KAMA_SLS_SEEDS", 1..=3) {
        let sc = Scenario {
            file_units: 100,
            voice_until_ns: 20 * SEC,
            stall_probe: true,
            ..sls_cell_base(seed)
        };
        sls_cell_print("G6/buyuk-dosya", &sc, &run(&sc));
    }
}

/// [ÖLÇÜM REJİMİ · G7] Tavan duruşu + duruş içindeki son ACK'in kaybı (deterministik iki geçiş):
/// birinci geçiş duruş yoklamasıyla en uzun duruşu bulur; hedef ACK = varışı duruşun içinde
/// (`[başlangıç, bitiş]`) olan SON ACK, yoksa duruş başladıktan sonra varan İLK ACK (düzenekte
/// ACK'ler FIFO ve kayıpsız olduğundan varış sırası = çıkış sırası). İkinci geçişte o ACK dönüş
/// hattını kullanır ve düşer. Duruşu bitiren iletimin nedeni (`EmitCause`) satıra yazılır.
/// [S1a düzeltme] "Tavan duruşu" yalnız bir ADAYDIR: duruş yoklaması iletimsizliği ölçer, nedenini
/// değil. [S1a düzeltme 2] Sınıf ([`Stall::ceiling_class`]) duruşun TAMAMI üzerinden, her tik
/// güncel koruma hızıyla hesaplanan tavan alt sınırına göre verilir; satıra duruş içindeki ACK
/// varışları ve hız değişimleri, en büyük ve ilk aşım (an/uçuş/alt sınır) yazılır. `olası` tavanla
/// tutarlıdır ama kanıtlanmamıştır; `hayır` alt sınır hiçbir tikte aşılmadı demektir. Mekanizma
/// 7/9 ya da F1 atfı yalnız `olası` sınıfında ve ayrıca kanıtla yapılabilir; ilk sürümün
/// başlangıç-anı sınıfı (hep `hayır`a kayıyordu) kanıt sayılmaz.
/// Senaryolar: (b)'nin düşüşü ve dürüst 150 birimlik dosya. Yalnız rapor; iddia: ikinci geçiş iki
/// kez koşunca aynı karar özetini verir ve tam bir ACK düşer.
#[test]
fn g7_cap_stall_with_the_last_ack_lost_report() {
    println!();
    for (seed, _) in tohum::all_seeds("KAMA_SLS_SEEDS", 1..=3) {
        let arms = [
            (
                "G7/dusus",
                Scenario {
                    rx: RxModel::PRODUCT,
                    loss: LossModel::Keyed,
                    ledger: true,
                    stall_probe: true,
                    ..drop_scenario(seed, true)
                },
            ),
            (
                "G7/durust",
                Scenario {
                    file_units: 150,
                    voice_until_ns: 40 * SEC,
                    stall_probe: true,
                    ..sls_cell_base(seed)
                },
            ),
        ];
        for (name, sc) in arms {
            let first = run(&sc);
            sls_cell_print(&format!("{name}/gecis1"), &sc, &first);
            let longest = first.stalls.iter().max_by_key(|x| x.len());
            let target = longest.and_then(|st| {
                let (from, end) = (st.from, st.to);
                first
                    .acks
                    .iter()
                    .rposition(|a| a.arrival >= from && a.arrival <= end)
                    .or_else(|| first.acks.iter().position(|a| a.arrival >= from))
                    .map(|i| (i, end))
            });
            let Some((index, end)) = target else {
                println!(
                    "SLS-HÜCRE {name}/gecis2 tohum={seed} atlandı: duruş yok ya da sonrasında \
                     ACK yok (en uzun {longest:?})"
                );
                continue;
            };
            let ended_by = if longest.is_some_and(|x| x.open) {
                "açık".to_string()
            } else {
                first
                    .emit_log
                    .iter()
                    .find(|e| e.at_ns == end && is_emission(e.cause))
                    .map_or("-".to_string(), |e| format!("{:?}", e.cause))
            };
            let target_at = first.acks[index].arrival;
            let second_sc = Scenario {
                rev_drop_ack: Some(index),
                ..sc.clone()
            };
            let second = run(&second_sc);
            let again = run(&second_sc);
            assert_eq!(
                second.iz.ozet(),
                again.iz.ozet(),
                "{name} tohum {seed}: ikinci geçiş belirlenimsiz"
            );
            assert_eq!(
                second.acks_dropped, 1,
                "{name} tohum {seed}: tek ACK düşmeli"
            );
            let longest2 = second.stalls.iter().max_by_key(|x| x.len());
            println!(
                "SLS-G7 {name} tohum={seed} durus1_ms={}..{} bitiren={ended_by} hedef_ack={index} \
                 hedef_varis_ms={} durus2_max_ms={} dosya1_s={} dosya2_s={} ptt_max1_s={} \
                 ptt_max2_s={} durus1_tavan={} durus1({}) durus2_tavan={} durus2_ms={} durus2({})",
                longest.map_or(0, |x| x.from / MS),
                end / MS,
                target_at / MS,
                second.stalls.iter().map(Stall::len).max().unwrap_or(0) / MS,
                bua_s(first.file_done_ns),
                bua_s(second.file_done_ns),
                bua_s(Some(first.voice_max_from(0)).filter(|&v| v != u64::MAX)),
                bua_s(Some(second.voice_max_from(0)).filter(|&v| v != u64::MAX)),
                longest.map_or("-", |x| x.ceiling_class()),
                longest.map_or("-".to_string(), Stall::detail),
                longest2.map_or("-", |x| x.ceiling_class()),
                longest2.map_or("-".to_string(), |x| format!(
                    "{}..{}",
                    x.from / MS,
                    x.to / MS
                )),
                longest2.map_or("-".to_string(), Stall::detail),
            );
            sls_cell_print(&format!("{name}/gecis2"), &second_sc, &second);
        }
    }
}

/// [S1a düzeltme 2 · G7] Sınıf duruşun tamamından verilir. Kırmızı (ilk sürüm): başlangıçta
/// sığan, duruşun ortasında hız kesmesiyle tavanı uçuşun altına inen duruş `hayır` sayılırdı.
/// Sayılar F1/G7 izinin büyüklüğünde: başlangıçta uçuş 116 000 B, alt sınır 133 574 B; 27 ms sonra
/// varan ACK hızı 11 045 → 8 238 B/s keser, alt sınır ≈ 99 600 B'a iner.
#[test]
fn stall_class_is_taken_over_the_whole_stall() {
    let pace_before = 11_045;
    let pace_after = 8_238;
    let lo_before = 133_574;
    let lo_after = lo_before * pace_after / pace_before;
    let mut st = Stall::begin(0, 5, pace_before);
    st.observe(0, 116_000, Some(lo_before));
    assert!(
        116_000 + MTU <= lo_before,
        "başlangıç örneği sığmalı (ilk sürümün `hayır`ı)"
    );
    st.note_events(27 * MS, 6, pace_after, 116_000, Some(lo_after));
    st.observe(27 * MS, 116_000, Some(lo_after));
    st.observe(28 * MS, 110_000, Some(lo_after));
    st.to = 2_000 * MS;
    assert_eq!(st.ceiling_class(), "olası");
    assert_eq!(st.first_exceed, Some((27 * MS, 116_000, lo_after)));
    assert_eq!(
        st.max_excess,
        Some(i64::try_from(116_000 + MTU - lo_after).expect("küçük"))
    );
    assert_eq!(
        st.events,
        vec![
            (27 * MS, StallEvent::Ack(6), 116_000, Some(lo_after)),
            (
                27 * MS,
                StallEvent::Pace(pace_after),
                116_000,
                Some(lo_after)
            )
        ]
    );

    let mut fits = Stall::begin(0, 0, pace_before);
    fits.observe(0, 50_000, Some(lo_before));
    fits.observe(MS, 50_000, Some(lo_after));
    assert_eq!(fits.ceiling_class(), "hayır");

    let mut unknown = Stall::begin(0, 0, 0);
    unknown.observe(0, 50_000, None);
    unknown.observe(MS, 50_000, Some(lo_before));
    assert_eq!(unknown.ceiling_class(), "belirsiz");

    let mut busy = Stall::begin(0, 0, 0);
    busy.note_events(MS, STALL_EVENT_CAP + 3, 0, 0, None);
    assert_eq!(busy.events.len(), STALL_EVENT_CAP);
    assert_eq!(busy.events_dropped, 3);
}

/// [S1a düzeltme 2 · G7] Koşu sonunda açık kalan duruş kaydedilir. Kırmızı (ilk sürüm): duruş
/// yalnız yeni bir iletimle kapanıyordu; koşu duruşun içinde bitince kayıt yoktu. Kurulum
/// kendinden konumlu: tam koşunun en uzun duruşu bulunur, koşu o duruşun bitişinde kesilir.
#[test]
fn stall_probe_records_the_stall_open_at_run_end() {
    let sc = Scenario {
        rx: RxModel::PRODUCT,
        loss: LossModel::Keyed,
        ledger: true,
        stall_probe: true,
        ..drop_scenario(1, true)
    };
    let full = run(&sc);
    let longest = full
        .stalls
        .iter()
        .filter(|x| !x.open && x.len() > STALL_MIN_NS + MS)
        .max_by_key(|x| x.len())
        .cloned()
        .expect("düzenekte en az bir kapalı duruş olmalı");
    let cut = Scenario {
        t_max_ns: longest.to,
        ..sc.clone()
    };
    let o = run(&cut);
    let last = o.stalls.last().expect("kesilen koşuda duruş kaydı olmalı");
    assert!(last.open, "son duruş açık işaretlenmeli: {last:?}");
    assert_eq!(last.from, longest.from, "aynı duruş (belirlenimli önek)");
    assert_eq!(last.to, longest.to - MS, "bitiş = son işlenen tik");
    assert_eq!(
        o.stalls.iter().filter(|x| x.open).count(),
        1,
        "yalnız sondaki duruş açık"
    );
}

/// [ÖLÇÜM REJİMİ · G11] Uzun hücre (130 s): gerçek ileri hat 0,9 × beyan (11 250 B/s),
/// algılanmamış daralma; dosya 1 400 birim (hat koşu boyunca dolu), PTT 120 s. 10 s pencerelerde
/// darboğaz beklemesinin en büyüğü (kapalı döngü kuyruğu) raporlanır. Yalnız rapor.
#[test]
fn g11_long_undetected_narrowing_report() {
    println!();
    for (seed, _) in tohum::all_seeds("KAMA_SLS_SEEDS", 1..=3) {
        let sc = Scenario {
            fwd_plan: vec![(0, PROFILE_UP * 9 / 10)],
            file_units: 1_400,
            voice_until_ns: 120 * SEC,
            t_max_ns: 130 * SEC,
            stall_probe: true,
            ..sls_cell_base(seed)
        };
        let o = run(&sc);
        sls_cell_print("G11/uzun-0.9P", &sc, &o);
        let windows: Vec<String> = (0..13u64)
            .map(|k| (o.max_wait_between(k * 10 * SEC, (k + 1) * 10 * SEC) / MS).to_string())
            .collect();
        println!(
            "SLS-G11 tohum={seed} kuyruk_10s_max_ms={}",
            windows.join(",")
        );
    }
}
