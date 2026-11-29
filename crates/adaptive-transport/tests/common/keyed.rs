//! [ANAHTARLI-KAYIP · tek kaynak] Mantıksal iletime anahtarlı kayıp kararı (yalnız test kodu).
//!
//! Neden: sıralı LCG kipinde kayıp kararı "sunulan kaçıncı datagram"a bağlıdır; bir kod
//! değişikliğinin eklediği ya da çıkardığı tek datagram (ACK, prob, kopya, parite) sonraki BÜTÜN
//! kararları kaydırır ve tek hücre farkı düzenek etkisi olabilir. Anahtarlı kipte karar mantıksal
//! iletimin saf işlevidir: `splitmix64(tohum, (uç, sınıf), kimlik, sıra) % 1000 < binde_kayıp`.
//!
//! Anahtar:
//! * uç: mühürleyen taraf (düzeneklerde tek gönderici [`SIDE_SIM`]; ürün fikstüründe Alice/Bob);
//! * sınıf: [`KEY_CLASS_UNIT`] (veri birimi; kimlik = birim kimliği), [`KEY_CLASS_FEC`] (FEC
//!   paritesi; kimlik = `blok << 16 | ESI`) ya da ürün fikstüründe denetim çerçevesinin tür baytı.
//!   Sınıf ayrı alandır: aynı sayısal kimlikli veri birimi ile parite AYNI anahtarı ALMAZ;
//! * sıra: o (sınıf, kimlik) öğesinin bu uçta kaçıncı iletimi (0 = ilk). Sıra iletim KARARINDA
//!   sayılır; darboğaz kuyruğunda düşen iletim de sayılır ([`OrdinalBook::next`] kuyruk
//!   denetiminden ÖNCE çağrılır): iki kol aynı mantıksal iletimi farklı anda verse de kaderi aynıdır.
//!
//! Bu dosya dört düzenekte AYNI kaynaktır (`asym_product_outcome` `#[path]` ile derler); her
//! düzenek [`assert_golden`] ile aynı altın vektörü sınar (sessiz ayrışma kırmızıdır).

use std::collections::HashMap;

/// Sınıf: veri birimi (kimlik = birim kimliği). Ürün fikstüründe 0x00 DATA, 0x05 parçalı DATA ve
/// 0x09 yalın PTT aynı sınıftır.
pub const KEY_CLASS_UNIT: u8 = 0x00;
/// Sınıf: FEC paritesi (kimlik = `blok << 16 | ESI`); `client_core::wire::FRAME_FEC` ile aynı
/// değer (ürün fikstürü bunu ayrıca `assert_eq!` ile sınar).
pub const KEY_CLASS_FEC: u8 = 0x01;
/// Ayrık olaylı düzeneklerin tek göndericisinin uç kodu (ürün fikstüründe Alice 0xA1, Bob 0xB0).
pub const SIDE_SIM: u8 = 1;

/// Sıra defterinin tavanı (SR-AUDIT-001: sınırlı bellek). Düzeneklerin en uzun koşusu birkaç bin
/// mantıksal öğe üretir; tavan bunun iki büyüklük mertebesi üstündedir ve dolması düzenek hatasıdır.
pub const ORDINAL_BOOK_CAP: usize = 1 << 18;

/// splitmix64 sonlandırıcısı (sabit, bağımlılıksız karıştırma).
pub fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Anahtarın binde değeri (0..1000): tohum ve (uç, sınıf, kimlik, sıra) anahtarının saf işlevi.
pub fn keyed_permille(seed: u64, side: u8, class: u8, id: u64, ordinal: u32) -> u64 {
    let mut h = splitmix64(seed);
    h = splitmix64(h ^ (u64::from(side) << 8 | u64::from(class)));
    h = splitmix64(h ^ id);
    h = splitmix64(h ^ u64::from(ordinal));
    h % 1000
}

/// Anahtarlı kayıp kararı: `permille == 0` ise asla.
pub fn keyed_lost(seed: u64, side: u8, class: u8, id: u64, ordinal: u32, permille: u64) -> bool {
    permille > 0 && keyed_permille(seed, side, class, id, ordinal) < permille
}

/// (sınıf, kimlik) başına iletim sırası (iletim kararında sayılır).
#[derive(Debug, Default, Clone)]
pub struct OrdinalBook {
    next: HashMap<(u8, u64), u32>,
}

impl OrdinalBook {
    /// Bu iletimin sırası (0 = ilk) ve defterin ilerletilmesi.
    pub fn next(&mut self, class: u8, id: u64) -> u32 {
        assert!(
            self.next.len() < ORDINAL_BOOK_CAP || self.next.contains_key(&(class, id)),
            "anahtarlı kayıp: sıra defteri tavanı ({ORDINAL_BOOK_CAP}) doldu"
        );
        let n = self.next.entry((class, id)).or_insert(0);
        let o = *n;
        *n = n.saturating_add(1);
        o
    }
}

/// Altın vektör: (tohum, uç, sınıf, kimlik, sıra) → binde değer. Değerler bu karmanın bağımsız
/// (64 bit maskeli) yeniden hesabıyla bulundu; bir düzenekte farklı çıkması kopyanın ayrıştığını
/// gösterir.
pub const GOLDEN: [(u64, u8, u8, u64, u32, u64); 8] = [
    (1, SIDE_SIM, KEY_CLASS_UNIT, 1_000_000, 0, 614),
    (1, SIDE_SIM, KEY_CLASS_UNIT, 1_000_000, 1, 873),
    (2, SIDE_SIM, KEY_CLASS_FEC, 3 << 16 | 9, 0, 517),
    (7, 0xA1, KEY_CLASS_UNIT, 42, 3, 671),
    (0x5A5B, 0xB0, 0x15, 0, 17, 828),
    (3, SIDE_SIM, KEY_CLASS_UNIT, 500_000, 0, 639),
    (10, 0xA1, KEY_CLASS_FEC, 5 << 16 | 8, 2, 973),
    (0, 0, 0, 0, 0, 776),
];

/// [`GOLDEN`] vektörünü ve iki sabit splitmix64 değerini sınar.
pub fn assert_golden() {
    assert_eq!(splitmix64(0), 0xe220_a839_7b1d_cdaf);
    assert_eq!(splitmix64(1), 0x910a_2dec_8902_5cc1);
    for (seed, side, class, id, ordinal, want) in GOLDEN {
        assert_eq!(
            keyed_permille(seed, side, class, id, ordinal),
            want,
            "altın vektör: tohum={seed} uç={side:#x} sınıf={class:#x} kimlik={id} sıra={ordinal}"
        );
    }
}
