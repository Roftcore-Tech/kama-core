//! [İZ-ÖZET] Deterministik "bit aynı" kanıt aracı (yalnız test kodu; ölçüm düzeneklerinin ortak
//! modülü: `start_budget_sim`, `starved_line_sim`, `ack_bitmap_return_loss`, `line_guard_sim`).
//!
//! Bir koşunun KARAR DİZİSİNİ tek 64 bitlik özete katlar. İzdüşüm sabittir ve sürümlüdür
//! ([`IZ_OZET_SURUM`]):
//!
//! * göndericinin emisyon / kayıp ilanı izinin her kaydı ([`EmitDiag`]'in beş alanı: `at_ns`,
//!   `seq`, `unit_id`, `cause` — [`cause_code`] sabit kodu —, `ref_seq`), iz sırasıyla;
//! * alıcının çıkardığı her ACK için (sim saati, kodlanmış çerçeve baytları), çıkış sırasıyla
//!   (dönüş hattında sonradan düşen ACK de sayılır: alıcının kararıdır);
//! * iki kayıt sayısı (emisyon kaydı, ACK).
//!
//! Özete GİRMEYENLER: `Debug` çıktısı, `diag_*` sayaçları ve erişimcileri, düzeneğin kendi ölçüleri
//! (bekleme, teslim, defter). Bu yüzden yalnız teşhis sayacı ekleyen bir değişiklik özeti
//! değiştiremez; özet değiştiyse karar dizisi değişmiştir.
//!
//! Özet KARAR DİZİSİNİ kanıtlar, iç durumu (pencere, uyanış sayısı, sayaçlar) değil: "özet aynı" =
//! "karar dizisi aynı"; "durum aynı" ayrı kanıt ister.
//!
//! Kesilme denetimi: göndericinin izi [`EMIT_LOG_CAP_AYNA`] kayıtta sessizce kesilir. Her düzenek
//! izi tek bir boşaltma noktasından akış hâlinde katlar; bir boşaltma penceresindeki birikim tavana
//! ulaşırsa kayıt düşmüş olabilir ve [`IzOzet::denetle`] kırmızıdır.

// Dört test crate'i bu modülü ayrı ayrı derler; her biri yardımcıların bir alt kümesini kullanır
// (ör. kayıtlı kip yalnız mutasyon sınamasında). Kullanılmayan yardımcı uyarısı bu yüzden kapalı.
#![allow(dead_code)]

use adaptive_transport::sender::{EmitCause, EmitDiag};

/// İzdüşümün sürümü: alan kümesi, kod tablosu ya da katlama sırası değişirse artar (farklı
/// sürümlü satırlar kıyaslanmaz).
pub const IZ_OZET_SURUM: u64 = 1;

/// `sender.rs` `EMIT_LOG_CAP` (crate içi, dışarı açık değil) aynası: göndericinin izi bu sayıda
/// kayıtta sessizce kesilir. Bir boşaltma penceresi bu sayıya ulaşırsa kayıt düşmüş olabilir.
pub const EMIT_LOG_CAP_AYNA: usize = 65_536;

/// Kayıtlı kipte (yalnız mutasyon sınaması) saklanan en çok kayıt (SR-AUDIT-001): iz tavanının 16
/// katı; kayıtlı kip yalnız tek bir kısa koşuda açılır. Aşılırsa sınama kırmızıdır (sessiz kesme
/// yok).
const KAYIT_TAVANI: usize = 16 * EMIT_LOG_CAP_AYNA;

/// Katlama akışlarının ayırıcı etiketleri (emisyon akışı, ACK akışı, son katlama): aynı sayısal
/// içerik farklı akışta farklı özet verir.
const ETIKET_EMIT: u64 = 0x4954_5f45_4d49_5401; // "IT_EMIT" + 1
const ETIKET_ACK: u64 = 0x4954_5f41_434b_0002; // "IT_ACK" + 2
const ETIKET_SON: u64 = 0x4954_5f53_4f4e_0003; // "IT_SON" + 3

/// splitmix64 sonlandırıcısı (S. Vigna; `starved_line_sim` anahtarlı kaybıyla aynı sabitler).
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Sıraya duyarlı katlama: `h' = splitmix64(h ^ w)`.
fn kat(h: u64, w: u64) -> u64 {
    splitmix64(h ^ w)
}

/// [`EmitCause`]'un sabit kodu. Enum sırasına bağlı değildir (`as` dönüşümü kullanılmaz): src'de
/// varyant sırası değişse de özet değişmez; yeni varyant bu eşleşmeyi derleme hatasıyla açar
/// (kod bilinçli verilir, sürüm gerekirse artar).
pub fn cause_code(c: EmitCause) -> u64 {
    match c {
        EmitCause::Data => 1,
        EmitCause::Retransmit => 2,
        EmitCause::PtoProbe => 3,
        EmitCause::Copy => 4,
        EmitCause::CopyPriority => 5,
        EmitCause::CopyEstablish => 6,
        EmitCause::FecParity => 7,
        EmitCause::LossPacketThreshold => 8,
        EmitCause::LossTimeThreshold => 9,
        EmitCause::PriorityHeadHole => 10,
        EmitCause::Confirmed => 11,
        EmitCause::AckFrame => 12,
    }
}

/// Kayıtlı kipin bir kaydı (mutasyon sınamasının girdisi).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IzKayit {
    Emit(EmitDiag),
    Ack { at_ns: u64, bytes: Vec<u8> },
}

/// Bir koşunun akış hâlinde katlanan özeti.
#[derive(Debug, Clone)]
pub struct IzOzet {
    emit_h: u64,
    ack_h: u64,
    emits: u64,
    acks: u64,
    /// Gözlenen en büyük boşaltma penceresi (kayıt). Özete girmez; kesilme denetimi.
    pencere_max: usize,
    /// Kayıtlı kip: kayıtların kopyası (yalnız mutasyon sınaması).
    kayit: Option<Vec<IzKayit>>,
}

impl Default for IzOzet {
    fn default() -> Self {
        Self::new()
    }
}

impl IzOzet {
    pub fn new() -> Self {
        Self {
            emit_h: splitmix64(ETIKET_EMIT),
            ack_h: splitmix64(ETIKET_ACK),
            emits: 0,
            acks: 0,
            pencere_max: 0,
            kayit: None,
        }
    }

    /// Kayıtları da saklayan özet (mutasyon sınaması için; [`IzOzet::mutasyonlar_ozeti_degistirir`]).
    pub fn kayitli() -> Self {
        Self {
            kayit: Some(Vec::new()),
            ..Self::new()
        }
    }

    fn sakla(&mut self, k: IzKayit) {
        if let Some(v) = self.kayit.as_mut() {
            assert!(
                v.len() < KAYIT_TAVANI,
                "İZ-ÖZET kayıtlı kip tavanı ({KAYIT_TAVANI}) doldu"
            );
            v.push(k);
        }
    }

    /// Göndericinin bir iz kaydı.
    pub fn emit(&mut self, e: &EmitDiag) {
        let mut h = self.emit_h;
        for w in [e.at_ns, e.seq, e.unit_id, cause_code(e.cause), e.ref_seq] {
            h = kat(h, w);
        }
        self.emit_h = h;
        self.emits += 1;
        self.sakla(IzKayit::Emit(*e));
    }

    /// Tek boşaltma noktasından alınmış bir pencere (`take_diag_emit_log` çıktısı): her kayıt
    /// sırayla katlanır, pencere boyu kesilme denetimine yazılır.
    pub fn emit_penceresi(&mut self, log: &[EmitDiag]) {
        self.pencere_gozle(log.len());
        for e in log {
            self.emit(e);
        }
    }

    /// Kayıtları başka yerde katlanan bir boşaltma penceresinin boyu (kesilme denetimi).
    pub fn pencere_gozle(&mut self, n: usize) {
        self.pencere_max = self.pencere_max.max(n);
    }

    /// Alıcının çıkardığı bir ACK: (sim saati, kodlanmış baytlar).
    pub fn ack(&mut self, at_ns: u64, bytes: &[u8]) {
        let mut h = kat(self.ack_h, at_ns);
        h = kat(h, bytes.len() as u64);
        for chunk in bytes.chunks(8) {
            let mut w = [0u8; 8];
            w[..chunk.len()].copy_from_slice(chunk);
            h = kat(h, u64::from_be_bytes(w));
        }
        self.ack_h = h;
        self.acks += 1;
        self.sakla(IzKayit::Ack {
            at_ns,
            bytes: bytes.to_vec(),
        });
    }

    /// 64 bitlik özet (sürüm, iki akış, iki kayıt sayısı).
    pub fn ozet(&self) -> u64 {
        let mut h = kat(splitmix64(ETIKET_SON), IZ_OZET_SURUM);
        for w in [self.emit_h, self.ack_h, self.emits, self.acks] {
            h = kat(h, w);
        }
        h
    }

    pub fn emits(&self) -> u64 {
        self.emits
    }

    pub fn acks(&self) -> u64 {
        self.acks
    }

    /// Makine okunur satır: `İZ-ÖZET v<sürüm> duzenek=<ad> <anahtar> ozet=<16 hex> emit=<n>
    /// ack=<n> pencere_max=<n>` (`pencere_max` özete girmez).
    pub fn satir(&self, duzenek: &str, anahtar: &str) -> String {
        format!(
            "İZ-ÖZET v{IZ_OZET_SURUM} duzenek={duzenek} {anahtar} ozet={:016x} emit={} ack={} \
             pencere_max={}",
            self.ozet(),
            self.emits,
            self.acks,
            self.pencere_max
        )
    }

    /// Özetin kanıt sayılabilirliği: ACK ve emisyon kaydı var (boş akış kanıt değildir) ve hiçbir
    /// boşaltma penceresi iz tavanına ulaşmadı (sessiz kesme yok).
    pub fn denetle(&self, etiket: &str) {
        assert!(self.acks > 0, "{etiket}: İZ-ÖZET'te ACK kaydı yok");
        assert!(self.emits > 0, "{etiket}: İZ-ÖZET'te emisyon kaydı yok");
        assert!(
            self.pencere_max < EMIT_LOG_CAP_AYNA,
            "{etiket}: boşaltma penceresi {} kayıt ≥ iz tavanı {EMIT_LOG_CAP_AYNA} (kesilmiş olabilir)",
            self.pencere_max
        );
    }

    /// Kayıtlardan yeniden kurulan özet (kayıtlı kip değil).
    fn yeniden(kayit: &[IzKayit]) -> Self {
        let mut o = Self::new();
        for k in kayit {
            match k {
                IzKayit::Emit(e) => o.emit(e),
                IzKayit::Ack { at_ns, bytes } => o.ack(*at_ns, bytes),
            }
        }
        o
    }

    /// Mutasyon sınaması (kayıtlı kip): kayıtlardan yeniden kurulan özet asılla aynıdır; ilk
    /// emisyon kaydının `at_ns`'ine 1 ns, ilk ACK'in son baytında 1 bit ve kayıt sayısında 1 fark
    /// (akışlar aynı) özeti AYRI AYRI değiştirir ve üç mutasyonun özeti birbirinden farklıdır.
    pub fn mutasyonlar_ozeti_degistirir(&self, etiket: &str) {
        let kayit = self
            .kayit
            .as_ref()
            .unwrap_or_else(|| panic!("{etiket}: mutasyon sınaması kayıtlı kip ister"));
        let taban = Self::yeniden(kayit);
        assert_eq!(
            taban.ozet(),
            self.ozet(),
            "{etiket}: kayıtlardan yeniden kurulan özet farklı"
        );
        let ilk_emit = kayit
            .iter()
            .position(|k| matches!(k, IzKayit::Emit(_)))
            .unwrap_or_else(|| panic!("{etiket}: emisyon kaydı yok"));
        let ilk_ack = kayit
            .iter()
            .position(|k| matches!(k, IzKayit::Ack { .. }))
            .unwrap_or_else(|| panic!("{etiket}: ACK kaydı yok"));
        let mut m1 = kayit.clone();
        if let IzKayit::Emit(e) = &mut m1[ilk_emit] {
            e.at_ns += 1;
        }
        let mut m2 = kayit.clone();
        if let IzKayit::Ack { bytes, .. } = &mut m2[ilk_ack] {
            let son = bytes
                .last_mut()
                .unwrap_or_else(|| panic!("{etiket}: boş ACK çerçevesi"));
            *son ^= 1;
        }
        let mut m3 = taban.clone();
        m3.emits += 1;
        let ozetler = [
            ("taban", taban.ozet()),
            ("at_ns+1", Self::yeniden(&m1).ozet()),
            ("ack_bit", Self::yeniden(&m2).ozet()),
            ("sayi+1", m3.ozet()),
        ];
        for (i, &(a, x)) in ozetler.iter().enumerate() {
            for &(b, y) in &ozetler[i + 1..] {
                assert_ne!(x, y, "{etiket}: mutasyon {a} ile {b} aynı özet");
            }
        }
    }
}
