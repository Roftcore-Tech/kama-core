//! [FAZ-1 / DÖNÜŞ-YOLU GÖZLEMİ] Geri-bildirim yolunun ölçülen durumu.
//!
//! **Neden:** transport'un birincil hedef rejimleri arasında *asimetrik yol* ve *bozulmuş dönüş
//! yolu* var, ama gönderici bugüne dek **ileri-yön kaybı ile dönüş-yolu bozulmasını ayırt
//! edemiyordu**: kayıp defteri yalnız ileri yönü görür, `ack_confidence` yalnız sessizliği ölçer,
//! `seen_count` telde taşınıp tüketilmiyordu (transport-v1 denetimi, tema A).
//!
//! **Kapsam (KASITLI OLARAK DAR):** bu modül YALNIZ GÖZLEMLER. Hiçbir kontrol yolu (pacing, ARQ,
//! FEC, congestion, confirm ufku) buradan beslenmez. Spec'in `return_bw`-türevli ACK decimation
//! gövdesi (§3.3-E FULL) spec tarafından ADIM-6'ya ertelenmiştir ve v1 kapsamı DIŞINDADIR; burada
//! üretilen `measured_return_bw_bps` o borcun ölçüm yarısıdır.
//!
//! **Mimari invaryant (INV-RETURN-1):** düşük dönüş bant genişliği ileri-yön kaybı DEĞİLDİR;
//! eksik ACK "DATA kayboldu" DEMEK DEĞİLDİR. Bu modül dört fiziksel büyüklüğü ayrı tutar:
//! kayıp · bant · gecikme · süreklilik.
//!
//! Determinizm: tamsayı EWMA, RNG yok, sabit bellek (ADR-17 / SR-AUDIT-001).
//!
//! **Bilinen sınır (dürüstlük notu):** `feedback_continuity_permille` KÜMÜLATİFTİR ve EWMA aralık
//! yeni ritme uyum sağladıkça anlık katkısı söner. Yani "yavaş ama düzenli" bir geri bildirim bir
//! süre sonra `Healthy` görünür; bozulmayı asıl gösteren doğrudan ölçümler
//! `measured_return_bw_bps` (debinin düşmesi) ve `ack_interval_ns` (ritmin uzaması)'dır.
//! Üçü BİRLİKTE okunmalıdır; testler (`r2_...`) bu üçlüyü pinler.

/// EWMA katsayısı (per-mille). Yeni örneğin ağırlığı = `EWMA_ALPHA/1000`.
const EWMA_ALPHA: u64 = 250;

/// `seen_count`/`sent` oranı için asgari kanıt — bunun altında yön-ayrımı BİLDİRİLMEZ.
/// (Az örnekte in-flight kuyruğu ileri-kaybı yapay olarak şişirir.)
const MIN_DIRECTION_EVIDENCE_DATAGRAMS: u64 = 8;

/// Alıcının belgelenmiş ACK sıklığı: her `ACK_FREQ_N` datagram'da bir SACK (receiver.rs:76).
/// Dönüş-yolu ACK kaybının MUTLAK referansı budur — göndericinin gözlediği "ACK başına datagram"
/// bu değerin çok üstündeyse aradaki fark dönüşte kaybolmuştur.
const RECEIVER_ACK_FREQ_N: u64 = 2;
/// `return_ack_loss` için asgari örnek (az örnekte oran gürültülü).
const MIN_ACK_LOSS_SAMPLES: u64 = 4;

/// `Degraded` eşiği: gözlenen ACK aralığı, EWMA aralığın bu katından büyükse süreklilik düşük.
const DEGRADED_GAP_MULT: u64 = 3;
/// `Dead` eşiği (aynı ölçekte, daha sert).
const DEAD_GAP_MULT: u64 = 12;

/// Dönüş yolunun sağlık sınıfı — yalnız gözlem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReturnPathHealth {
    /// Henüz yeterli ACK örneği yok (kuruluş fazı dâhil).
    #[default]
    Unknown,
    /// Geri bildirim beklenen ritimde akıyor.
    Healthy,
    /// Geri bildirim seyrekleşti ama tamamen kesilmedi.
    Degraded,
    /// Geri bildirim fiilen kesildi (ileri yön hâlâ akıyor olabilir!).
    Dead,
}

/// Dönüş yolunun ölçülen anlık durumu (salt gözlem; `Copy`, sabit boyut).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReturnPathState {
    /// Ölçülen dönüş bant genişliği (B/s): ACK/kontrol telinin gözlenen debisi (EWMA).
    /// **`EAI_RETURN_BW_PRIOR` (31 B/s) İLE KARIŞTIRILMAZ:** o bir en-kötü-durum ÖNSELİDİR,
    /// bu ise ölçümdür. Örnek yokken 0.
    pub measured_return_bw_bps: u64,
    /// Gözlenen ACK varış aralığı (ns, EWMA).
    pub ack_interval_ns: u64,
    /// Son ACK'ten bu yana geçen süre (ns).
    pub silence_ns: u64,
    /// Süreklilik: beklenen ACK penceresi başına gerçekleşen ACK oranı (per-mille, 1000 = kesintisiz).
    pub feedback_continuity_permille: u32,
    /// **İLERİ-YÖN kaybı** (per-mille): `(sent_{n-1} − seen_n) / sent_{n-1}` — bir-ACK gecikmeli
    /// KÜMÜLATİF oran. Seyrek geri bildirimde OLDUĞUNDAN AZ gösterir (muhafazakâr); dönüş-yolu
    /// bozulmasını ASLA ileri yola yazmaz. Kanıt eşiğinin altında 0 ve `direction_evidence=false`.
    pub forward_loss_permille: u32,
    /// **DÖNÜŞ-YOLU bozulması** (per-mille): kaçırılan geri-bildirim penceresi oranı.
    /// İleri-yön kaybından BAĞIMSIZ türetilir (INV-RETURN-1).
    pub return_impairment_permille: u32,
    /// Yön-ayrımı için yeterli kanıt var mı (`seen_count` taşıyan ≥2 V2 ACK ve ≥8 datagram).
    pub direction_evidence: bool,
    /// Tahmin güveni (per-mille): örnek sayısıyla doyan basit bir ölçü.
    pub confidence_permille: u32,
    /// Sağlık sınıfı.
    pub health: ReturnPathHealth,
    /// **DÖNÜŞ-YOLU ACK kaybı** (per-mille) — MUTLAK ölçü: alıcı her `ACK_FREQ_N`(=2) datagram'da
    /// bir SACK üretir; gönderici ACK başına bundan çok daha fazla datagram yolladıysa aradaki
    /// fark dönüş yolunda kaybolmuştur: `1000 × (1 − ACK_FREQ_N / datagram_per_ack)`.
    /// `ack_samples < 4` iken 0. İleri-yön ölçüsünden TAMAMEN bağımsızdır.
    pub return_ack_loss_permille: u32,
    /// ACK başına gözlenen datagram (×100; 200 = alıcının nominal ritmi).
    pub datagrams_per_ack_x100: u64,
    /// Gözlenen ACK sayısı (kümülatif).
    pub ack_samples: u64,
    /// `seen_count` taşıyan (V2) ACK sayısı.
    pub v2_samples: u64,
}

/// Bir ACK'in gözlem girdisi. Motor davranışını DEĞİŞTİRMEZ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AckObservation {
    /// ACK datagram'ının TELDEKİ boyutu (mühürlü; kabuk dâhil).
    pub wire_bytes: u64,
    /// `AckFrame.seen_count` — alıcının GÖRDÜĞÜ kümülatif datagram sayısı (yalnız V2).
    pub seen_count: u32,
    /// Çerçeve V2 mi (yani `seen_count` anlamlı mı).
    pub v2: bool,
    /// Göndericinin bu ACK'i aldığı andaki kümülatif TX datagram sayısı.
    pub sent_datagrams: u64,
}

/// Sabit bellekli dönüş-yolu gözlemcisi.
#[derive(Debug, Clone, Default)]
pub struct ReturnPathObserver {
    last_ack_ns: u64,
    ack_interval_ewma_ns: u64,
    return_bw_ewma_bps: u64,
    ack_samples: u64,
    v2_samples: u64,
    /// Bir önceki ACK'te alıcının gördüğü kümülatif datagram sayısı.
    prev_seen: u64,
    /// Bir önceki ACK ANINDA göndericinin yollamış olduğu kümülatif datagram sayısı
    /// (bir-ACK gecikme: aradaki in-flight kuyruğu ileri-kayıp sayılmasın).
    prev_sent_at_ack: u64,
    forward_loss_permille: u32,
    direction_evidence: bool,
    /// En son gözlenen kümülatif TX datagram sayısı (ACK-başına-datagram için).
    last_sent_seen: u64,
    /// Kaçırılan geri-bildirim penceresi (kümülatif) ve beklenen pencere sayısı.
    missed_windows: u64,
    expected_windows: u64,
}

fn ewma(prev: u64, sample: u64) -> u64 {
    if prev == 0 {
        return sample;
    }
    (prev.saturating_mul(1000 - EWMA_ALPHA) + sample.saturating_mul(EWMA_ALPHA)) / 1000
}

impl ReturnPathObserver {
    /// Bir ACK gözlendi. `now_ns` monotondur.
    pub fn on_ack(&mut self, obs: AckObservation, now_ns: u64) {
        let gap = now_ns.saturating_sub(self.last_ack_ns);
        if self.last_ack_ns > 0 && gap > 0 {
            // Süreklilik: bu boşluk kaç "beklenen pencere" kaçırdı?
            if self.ack_interval_ewma_ns > 0 {
                let windows = gap / self.ack_interval_ewma_ns.max(1);
                self.expected_windows = self.expected_windows.saturating_add(windows.max(1));
                self.missed_windows = self
                    .missed_windows
                    .saturating_add(windows.saturating_sub(1));
            }
            self.ack_interval_ewma_ns = ewma(self.ack_interval_ewma_ns, gap);
            // Ölçülen dönüş debisi: bu ACK'in teldeki boyu / geçen süre.
            let bps = obs
                .wire_bytes
                .saturating_mul(1_000_000_000)
                .checked_div(gap)
                .unwrap_or(0);
            self.return_bw_ewma_bps = ewma(self.return_bw_ewma_bps, bps);
        }
        self.last_ack_ns = now_ns;
        self.ack_samples = self.ack_samples.saturating_add(1);

        // ── YÖN AYRIMI (§2.2: seen≪sent ⇒ ileri kayıp; seen≈sent ama ACK yok ⇒ dönüş kaybı) ──
        //
        // [DÜZELTME 2026-09-08, R0–R5 ölçümüyle ÇÜRÜTÜLDÜ] İlk uygulama iki DELTA'yı kıyaslıyordu
        // (Δseen [t_{n-1},t_n] vs Δsent [t_{n-2},t_{n-1}]) — pencereler HİZASIZDI ve seyrek ACK'li
        // hücrelerde (R2/R3/R5) TEMİZ ileri yolda %75–80 yapay "ileri kayıp" üretiyordu
        // (INV-RETURN-1 ihlali; ölçüm: reports/phase1-return-path/).
        //
        // Doğru form BİR-ACK GECİKMELİ KÜMÜLATİF orandır: alıcı ACK_n'i kurarken göndericinin en
        // fazla ACK_{n-1} anındaki kadarını görmüş olabilir (aradaki ~1 RTT'lik uçuş henüz
        // varmamıştır) ⇒ ileri_kayıp = (sent_{n-1} − seen_n) / sent_{n-1}.
        //
        // YAPISAL OLARAK MUHAFAZAKÂR: geri bildirim seyrekleştikçe `sent_{n-1}` daha geride kalır
        // ve ölçü ileri kaybı OLDUĞUNDAN AZ gösterir; dönüş bozulmasını ASLA ileri yola yazmaz.
        // Faz-1'in koruması gereken invaryant tam olarak budur.
        if obs.v2 {
            self.v2_samples = self.v2_samples.saturating_add(1);
            let seen = u64::from(obs.seen_count);
            let base = self.prev_sent_at_ack; // sent_{n-1}
            if base >= MIN_DIRECTION_EVIDENCE_DATAGRAMS {
                let lost = base.saturating_sub(seen);
                self.forward_loss_permille = u32::try_from(lost.saturating_mul(1000) / base)
                    .unwrap_or(1000)
                    .min(1000);
                self.direction_evidence = true;
            }
            self.prev_seen = seen;
            self.prev_sent_at_ack = obs.sent_datagrams;
        }
        self.last_sent_seen = obs.sent_datagrams;
    }

    /// Anlık durum. `now_ns` ile sessizlik ve sağlık türetilir.
    #[must_use]
    pub fn state(&self, now_ns: u64) -> ReturnPathState {
        let silence = if self.last_ack_ns == 0 {
            0
        } else {
            now_ns.saturating_sub(self.last_ack_ns)
        };
        let cont = if self.expected_windows == 0 {
            1000
        } else {
            let ok = self.expected_windows.saturating_sub(self.missed_windows);
            u32::try_from(ok.saturating_mul(1000) / self.expected_windows.max(1)).unwrap_or(1000)
        };
        // Dönüş-yolu ACK kaybı: alıcının nominal ritmine göre MUTLAK oran.
        let dpa_x100 = self
            .last_sent_seen
            .saturating_mul(100)
            .checked_div(self.ack_samples)
            .unwrap_or(0);
        let ack_loss = if self.ack_samples < MIN_ACK_LOSS_SAMPLES || dpa_x100 == 0 {
            0
        } else {
            let nominal = RECEIVER_ACK_FREQ_N.saturating_mul(100);
            if dpa_x100 <= nominal {
                0
            } else {
                u32::try_from(1000 - (nominal.saturating_mul(1000) / dpa_x100)).unwrap_or(0)
            }
        };
        let health = self.health(silence, ack_loss);
        // Güven: 8 örnekte doyar (kaba, deterministik).
        let confidence = u32::try_from((self.ack_samples.min(8) * 1000) / 8).unwrap_or(0);
        ReturnPathState {
            measured_return_bw_bps: self.return_bw_ewma_bps,
            ack_interval_ns: self.ack_interval_ewma_ns,
            silence_ns: silence,
            feedback_continuity_permille: cont,
            forward_loss_permille: if self.direction_evidence {
                self.forward_loss_permille
            } else {
                0
            },
            return_impairment_permille: 1000u32.saturating_sub(cont),
            direction_evidence: self.direction_evidence,
            confidence_permille: confidence,
            return_ack_loss_permille: ack_loss,
            datagrams_per_ack_x100: dpa_x100,
            health,
            ack_samples: self.ack_samples,
            v2_samples: self.v2_samples,
        }
    }

    /// Sağlık: İKİ bağımsız kanıt — (a) anlık sessizlik (ritme göre), (b) ACK kaybının MUTLAK
    /// oranı (alıcının nominal ritmine göre). (b) EWMA'nın yeni ritme uyum sağlamasından
    /// ETKİLENMEZ; R5 gibi "yavaş ama düzenli" bozulmayı yakalayan budur.
    fn health(&self, silence_ns: u64, ack_loss_permille: u32) -> ReturnPathHealth {
        if self.ack_samples < 2 || self.ack_interval_ewma_ns == 0 {
            return ReturnPathHealth::Unknown;
        }
        let base = self.ack_interval_ewma_ns;
        if silence_ns >= base.saturating_mul(DEAD_GAP_MULT) || ack_loss_permille >= 800 {
            ReturnPathHealth::Dead
        } else if silence_ns >= base.saturating_mul(DEGRADED_GAP_MULT) || ack_loss_permille >= 300 {
            ReturnPathHealth::Degraded
        } else {
            ReturnPathHealth::Healthy
        }
    }
}

/// [S2 · ACK KAYBI KANITI] Bir bitmap ACK'inin (0x15/0x16) dönüş yolu ACK kaybı hakkında söylediği.
/// `L2` = göndericinin şimdiye dek aldığı en büyük bitmap ACK `largest`'ı; `b` = çerçevenin tabanı.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AckLossClass {
    /// `b ≤ L2`: kapsam tam ve alıcının önceki çıkan ACK'i göndericiye ulaştı (kırpma tabanı yalnız
    /// büyütür, `receiver.rs` `ack_frame`); yeni kayıp yok.
    NoNewLoss,
    /// Taban tel tavanına kırpılmış (`largest − b == ACK_BITMAP_MAX_BITS`) ya da bozuk (`b >
    /// largest`): taban alıcının geçmişini temsil etmez, kanıt yok.
    Unknown,
    /// `b == L2 + 1`: ya tek ACK kayboldu (planlı taban iki ACK geride) ya da bu bir alarm ACK'idir
    /// (taban bir ACK geride, `back() + 1`). Tel ikisini ayırmaz.
    Ambiguous,
    /// `b > L2 + 1`: `largest`'ı `(L2, b)` aralığında olan en az bir ACK alıcıdan çıktı ve
    /// göndericiye ulaşmadı.
    Certain,
    /// Bayat ACK (`largest ≤ L2`) son KESİN'in `(L2_eski, b)` aralığına düştü: o KESİN'in dayandığı
    /// ACK kaybolmamış, dönüşte yeniden sıralanmıştı (KESİN geri alınır).
    CancelsCertain,
}

/// [S2 · ACK KAYBI KANITI] Saf sınıflayıcı: ardışık bitmap ACK'lerinin `[b, largest]` kanıt
/// aralıklarından dönüş yolu ACK kaybını çıkarır.
///
/// **Uzay:** girdiler alıcının ACK'lediği datagram sıra numarası uzayındadır. İstemci çalışma
/// zamanında bu PN uzayıdır ve PN → motor seq eşlemesinden ÖNCE beslenir: seq uzayında mühürleme
/// hatası ve eşleme tablosu budaması ACK kaybı olmadan tabanı `L2 + 1`'in ötesine iterdi (sahte
/// KESİN). Sim düzeneklerinde PN = seq. Tür ve kripto bilmez (INV-ENGINE-SOC).
///
/// **Alıcı sözleşmesi** (`receiver::Receiver`, `BITMAP_REPEAT` = n, bugün 3): planlı ACK tabanı n
/// önceki farklı `largest`'lı çıkan ACK'in `largest + 1`'i (sınıflar n'den bağımsızdır: taban
/// `L2 + 1`'i aşıyorsa arada raporlanmamış seq vardır; n = 3'te bu ancak ardışık ≥ 3 ACK kaybında olur), alarm ACK'inin tabanı bir öncekinin; eşit
/// `largest` geçmişe yazılmaz. Eski alıcının `[L, L]` geçmişi tabanı en çok `L2 + 1` yapar
/// (belirsiz; KESİN üretmez). Sınıf sırası: bayat (`largest ≤ L2`; geçmiş güncellenmez) → yeni kayıp
/// yok → bilinmez → belirsiz → KESİN. İlk ACK'te `L2` yoktur (sınıf yok). Sabit bellek (ADR-17).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AckLossEvidence {
    last_largest: Option<u64>,
    /// Son KESİN'in açık aralığı `(L2_eski, b)`; en çok bir iptal.
    certain_gap: Option<(u64, u64)>,
}

impl AckLossEvidence {
    /// `L2` (henüz bitmap ACK alınmadıysa `None`).
    #[must_use]
    pub fn last_largest(&self) -> Option<u64> {
        self.last_largest
    }

    /// Bir bitmap ACK'inin kapsayıcı kanıt aralığı `[base, largest]` (tam sayaç). `None` = sınıf yok
    /// (ilk ACK; aralık dışı bayat ACK).
    pub fn classify(&mut self, base: u64, largest: u64) -> Option<AckLossClass> {
        let Some(l2) = self.last_largest else {
            self.last_largest = Some(largest);
            return None;
        };
        if largest <= l2 {
            let cancels = self
                .certain_gap
                .is_some_and(|(lo, hi)| largest > lo && largest < hi);
            if cancels {
                self.certain_gap = None;
                return Some(AckLossClass::CancelsCertain);
            }
            return None;
        }
        self.last_largest = Some(largest);
        let class = if base <= l2 {
            AckLossClass::NoNewLoss
        } else if base > largest || largest - base >= crate::ack::ACK_BITMAP_MAX_BITS {
            AckLossClass::Unknown
        } else if base == l2.saturating_add(1) {
            AckLossClass::Ambiguous
        } else {
            self.certain_gap = Some((l2, base));
            AckLossClass::Certain
        };
        Some(class)
    }
}

/// [S2o · DÖNÜŞ OWD] Ardışık iki "yeni kayıp yok" bitmap ACK'inden dönüş tek yön gecikmesinin
/// değişimi (ns, işaretli):
/// `Δret_k = (RTTnet_k − RTTnet_{k−1}) − Δfwd_k`, `Δfwd_k = rx_span_k − (send(L_k) − send(sf_k))`.
/// `RTTnet = varış − send(L) − ack_delay − ACK serileşmesi`; `sf_k = L_{k−1} + 1` (alıcı aralığı son
/// çıkan ACK'in en büyüğünden sonra başlatır). `sf_k` ile `L_{k−1}` ardışık iletimlerdir: kalan hata
/// ileri darboğazda en çok bir datagram serileşmesidir.
#[must_use]
pub fn return_owd_delta_ns(
    prev_rttnet_ns: u64,
    rttnet_ns: u64,
    rx_span_ns: u64,
    send_span_ns: u64,
) -> i64 {
    let d = (i128::from(rttnet_ns) - i128::from(prev_rttnet_ns))
        - (i128::from(rx_span_ns) - i128::from(send_span_ns));
    i64::try_from(d).unwrap_or(if d < 0 { i64::MIN } else { i64::MAX })
}

/// [S2o · DÖNÜŞ OWD] Kayan toplamın örnek sayısı.
pub const N_OWD_SAMPLES: usize = 2;

/// [S12b · DÖNÜŞ OWD EŞİĞİ] Dönüş gecikmesi artışı eşiği (ns): en büyük ACK datagramının
/// (`ACK_DATAGRAM_MAX_LINE_BYTES`) dönüş hattında serileşmesi (62 B/s → 129 / 62 ≈ 2,08 s). Bundan
/// küçük artış ACK boyu farkı ve ACK'in önünde serileşen bir datagramdan ayrılamaz. Dönüş hızı 0 →
/// `u64::MAX` (tetik yok).
#[must_use]
pub fn ret_owd_rise_ns(return_bps: u64) -> u64 {
    (u128::from(crate::ack::ACK_DATAGRAM_MAX_LINE_BYTES as u64) * 1_000_000_000)
        .checked_div(u128::from(return_bps))
        .map_or(u64::MAX, |ns| u64::try_from(ns).unwrap_or(u64::MAX))
}

/// [S2o · DÖNÜŞ OWD] Son [`N_OWD_SAMPLES`] `Δret` örneği (ACK sıra numarasıyla) ve toplam örnek
/// sayısı. Sabit bellek.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReturnOwdTrend {
    samples: std::collections::VecDeque<(u64, i64)>,
    total: u64,
}

impl ReturnOwdTrend {
    /// `ord` sıra numaralı ACK'in örneği.
    pub fn push(&mut self, ord: u64, delta_ns: i64) {
        if self.samples.len() >= N_OWD_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back((ord, delta_ns));
        self.total = self.total.saturating_add(1);
    }

    /// Son [`N_OWD_SAMPLES`] örneğin toplamı (ns).
    #[must_use]
    pub fn trend_ns(&self) -> i64 {
        self.samples
            .iter()
            .fold(0i64, |acc, &(_, d)| acc.saturating_add(d))
    }

    /// Şimdiye dek alınan örnek sayısı.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.total
    }

    /// [S12b] Penceredeki örnekleri siler (tetikten sonra aynı basamak kayan toplamda iki kez
    /// sayılmaz); toplam sayı kalır.
    pub fn clear_window(&mut self) {
        self.samples.clear();
    }

    /// Penceredeki örnekler (eskiden yeniye).
    pub fn window(&self) -> impl Iterator<Item = (u64, i64)> + '_ {
        self.samples.iter().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ret_owd_rise_ns, return_owd_delta_ns, AckLossClass as C, AckLossEvidence, ReturnOwdTrend,
    };
    use crate::ack::ACK_BITMAP_MAX_BITS;

    const MS: u64 = 1_000_000;

    #[test]
    fn first_ack_has_no_class_and_repeat_coverage_is_no_new_loss() {
        let mut d = AckLossEvidence::default();
        assert_eq!(d.classify(0, 10), None, "başlangıç: L2 yok");
        assert_eq!(d.last_largest(), Some(10));
        // Geçmiş kısa: taban 0.
        assert_eq!(d.classify(0, 20), Some(C::NoNewLoss));
        // Geçmiş [10, 20]: taban 11 ≤ L2 = 20.
        assert_eq!(d.classify(11, 30), Some(C::NoNewLoss));
    }

    #[test]
    fn single_loss_is_ambiguous_then_no_new_loss_and_double_loss_is_certain() {
        // Alıcı çıkardı: 10, 20, 30 (kayıp), 40, 50 (kayıp), 60 (kayıp), 70, 80.
        let mut d = AckLossEvidence::default();
        assert_eq!(d.classify(0, 10), None);
        assert_eq!(d.classify(0, 20), Some(C::NoNewLoss));
        assert_eq!(d.classify(21, 40), Some(C::Ambiguous), "tek kayıp");
        assert_eq!(
            d.classify(31, 50),
            Some(C::NoNewLoss),
            "ardından planlı ACK"
        );
        let mut e = AckLossEvidence::default();
        e.classify(0, 10);
        e.classify(0, 20);
        // 30 ve 40 kayboldu: 50'nin tabanı 31 > L2 + 1 = 21.
        assert_eq!(e.classify(31, 50), Some(C::Certain), "ardışık iki kayıp");
        assert_eq!(e.classify(41, 60), Some(C::NoNewLoss));
    }

    #[test]
    fn alarm_after_loss_is_certain_alarm_without_loss_is_ambiguous() {
        let mut d = AckLossEvidence::default();
        d.classify(0, 10);
        // Kayıpsız alarm ACK'i: taban son çıkanın (10) + 1.
        assert_eq!(d.classify(11, 15), Some(C::Ambiguous));
        // 20 kayboldu, alarm ACK'inin tabanı 21 > L2 + 1 = 16.
        assert_eq!(d.classify(21, 25), Some(C::Certain));
    }

    #[test]
    fn stale_has_no_class_and_does_not_update_history() {
        let mut d = AckLossEvidence::default();
        d.classify(0, 10);
        d.classify(0, 20);
        assert_eq!(d.classify(0, 20), None, "eşit largest");
        assert_eq!(d.classify(0, 15), None, "bayat");
        assert_eq!(d.last_largest(), Some(20), "geçmiş güncellenmedi");
        assert_eq!(d.classify(21, 30), Some(C::Ambiguous));
    }

    #[test]
    fn stale_ack_inside_certain_gap_cancels_once() {
        let mut d = AckLossEvidence::default();
        d.classify(0, 10);
        d.classify(0, 20);
        assert_eq!(d.classify(31, 50), Some(C::Certain));
        // 30 dönüşte yeniden sıralanıp geç geldi: (20, 31) içinde → iptal.
        assert_eq!(d.classify(11, 30), Some(C::CancelsCertain));
        assert_eq!(d.classify(11, 25), None, "tek iptal");
        // Aralık dışı bayat (40 ≥ taban 31): iptal değil.
        let mut e = AckLossEvidence::default();
        e.classify(0, 10);
        e.classify(0, 20);
        e.classify(31, 50);
        assert_eq!(e.classify(21, 40), None);
    }

    #[test]
    fn full_coverage_wins_over_clip_and_clipped_base_is_unknown() {
        let mut d = AckLossEvidence::default();
        d.classify(0, 10);
        let l = 10 + ACK_BITMAP_MAX_BITS + 100;
        assert_eq!(d.classify(l - ACK_BITMAP_MAX_BITS, l), Some(C::Unknown));
        assert_eq!(d.classify(l + 5, l + 1), Some(C::Unknown), "bozuk girdi");
        // Kırpılmış ama b ≤ L2: kırpma tabanı yalnız büyütür, kapsam yine tam.
        let mut e = AckLossEvidence::default();
        e.classify(0, 100);
        let l = 100 + ACK_BITMAP_MAX_BITS - 10;
        assert_eq!(e.classify(l - ACK_BITMAP_MAX_BITS, l), Some(C::NoNewLoss));
    }

    #[test]
    fn old_receiver_equal_largest_history_never_certain() {
        // a4081b2d öncesi alıcı: eşit largest geçmişe yazılır ([L, L]); planlı taban L + 1.
        let mut d = AckLossEvidence::default();
        d.classify(0, 10);
        d.classify(0, 20);
        assert_eq!(d.classify(11, 20), None, "eşit largest ACK");
        assert_eq!(d.classify(21, 30), Some(C::Ambiguous));
        assert_eq!(d.classify(21, 40), Some(C::NoNewLoss));
    }

    #[test]
    fn u16_wrap_is_resolved_before_classify() {
        let span = |base: u64, largest: u64| {
            let f = crate::ack::AckFrame::bitmap_from_received(
                base..largest,
                largest,
                base,
                0,
                0,
                0,
                crate::ack::RX_SPAN_NONE,
                largest,
            );
            f.evidence_span_full(largest + 1).expect("bitmap çerçevesi")
        };
        let mut d = AckLossEvidence::default();
        let (b, l) = span(65_500, 65_530);
        assert_eq!(d.classify(b, l), None);
        let (b, l) = span(65_500, 65_540); // tel largest = 4
        assert_eq!((b, l), (65_500, 65_540));
        assert_eq!(d.classify(b, l), Some(C::NoNewLoss));
        let (b, l) = span(65_541, 65_560);
        assert_eq!(d.classify(b, l), Some(C::Ambiguous));
    }

    /// Sabit dönüş gecikmesi, ileri kuyruk büyüyor (ileri OWD +0,4 s): Δret = 0. Dönüş +2,5 s:
    /// Δret = +2,5 s.
    #[test]
    fn owd_delta_separates_forward_growth_from_return_step() {
        // ACK k−1: send(L)=1 s, RTTnet 0,9 s. ACK k: sf gönderimi 1,1 s, L gönderimi 3 s; alıcıda
        // sf → L arası 2,3 s (ileri kuyruk 0,4 s büyüdü: 1,9 s gönderim + 0,4 s).
        let d = return_owd_delta_ns(900 * MS, 1_300 * MS, 2_300 * MS, 1_900 * MS);
        assert_eq!(d, 0);
        let d = return_owd_delta_ns(900 * MS, 3_800 * MS, 2_300 * MS, 1_900 * MS);
        assert_eq!(d, 2_500 * 1_000_000);
        let d = return_owd_delta_ns(3_800 * MS, 900 * MS, 1_900 * MS, 1_900 * MS);
        assert_eq!(d, -2_900 * 1_000_000);
    }

    #[test]
    fn owd_trend_sums_last_two_samples() {
        let mut t = ReturnOwdTrend::default();
        t.push(1, 100);
        assert_eq!(t.trend_ns(), 100);
        t.push(2, 2_000);
        t.push(4, -50);
        assert_eq!(t.trend_ns(), 1_950, "yalnız son iki örnek");
        assert_eq!(t.total(), 3);
        assert_eq!(t.window().collect::<Vec<_>>(), vec![(2, 2_000), (4, -50)]);
    }

    /// [S12b] Eşik: en büyük ACK datagramının dönüş serileşmesi; 62 B/s → 129 / 62 s ≈ 2,08 s.
    #[test]
    fn return_rise_threshold_is_largest_ack_serialization() {
        assert_eq!(ret_owd_rise_ns(62), 129 * 1_000_000_000 / 62);
        assert_eq!(ret_owd_rise_ns(0), u64::MAX);
    }
}
