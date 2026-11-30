# TRANSPORT P0 — tek kaynak belge (adaptif ACK, ACK sıkıştırma, asimetrik yol)

Durum tarihi: 2026-11-30 · Dal: `yerel/a1-mekanizma` · Belgenin yazıldığı HEAD: `5c5b39b4`
Bu belge denetim, planlama, uygulama ve deney evrelerinin ortak kaynağıdır. Spec'lerin yerine
geçmez (çelişkide `specs/` ve sahibin tarihli kararı kazanır, CLAUDE.md §3); burada yalnız P0
kapsamının kararları, kuralları, durumu ve kanıtı tutulur. Güncelleyen her değişiklik bu belgeyi
aynı commit'te günceller.

---

## 1. P0 kapsamı ve bitiş ölçütü

Sahip (2026-11-30): "We will not attempt to solve every known transport problem simultaneously."

P0 = yalnız şunlar:
1. Süren taşıma katmanı uygulamalarını bitirmek.
2. Aşağıdaki 20 RFC kökenli kuralı (§2) **doğrulamak** ve eksikleri uygulamak.
3. ACK sıkıştırmayı (ACK compression / stretch ACK) tamamlamak.
4. Adaptif ACK'i eksik mekanizmaları ve gerekli korumalarıyla tamamlamak.
5. Bu mekanizmaların taşıma mimarisinin geri kalanıyla etkileşimini doğrulamak.

P0 bitiş ölçütü (hepsi birlikte):
- §2'deki her kural için durum "uygulandı + testle sabitlendi", "kodda var + kanıtla doğrulandı"
  ya da "sahip kararıyla kapsam dışı" olacak; "doğrulanmadı" kalmayacak.
- Onaylı tel değişikliği (§3 K2) eski uçla bayt-uyumlu, kodlayıcı/çözücü simetrik, durum makinesi
  etkileşimi testli olarak girecek.
- K4 (ölçüm boşluğunda gerçek hız düşüşü) §3'teki kapsamla uygulanacak.
- Tam test takımı (`§8`): tabana göre yeni kırmızı yok; fmt + clippy `-D warnings` temiz.
- Transport metriklerinde (kuyruk düşüşü, duruş, dosya süresi) gerileme ya da kabul edilmiş
  gerilemenin gerekçesi bu belgede.

Kapsam dışı: §9 birikim listesi. Taşıma mimarisi quinn ile değiştirilmez (sahip).

---

## 2. 20 RFC kökenli kural (sahibin listesi, aynen) ve durum

Kaynak metin sahibin 2026-11-29 mesajıdır. RFC numaraları kuralın kökenidir; **bölüm numaraları
denetim evresinde RFC metninden doğrulanacaktır** (aşağıda "§?" = doğrulanmadı).

### A. RFC 3449 — altyapı, kuyruk ve yol fiziği

| # | Kural (sahibin metni, özet değil) | Köken | Durum (2026-11-30) | Kanıt |
|---|---|---|---|---|
| A1 | Fiziksel asimetri tabanlı başlangıç oranı: `k = (C_ileri / C_donus) / (S_veri / S_ACK)`; ACK kaybı/gecikme beklemeden başlangıç ACK oranı en az k. | RFC 3449 §? (normalized bandwidth ratio) | Fonksiyon + değişmez testi. Alıcı R = k / Y (Y = %25 → 4k); profilde k = 13,298, R ≈ 53. | `829f0237`; `receiver::k_ratio_tests` |
| A2 | DF biti aktif, PMTUD, IP parçalanması yasak; ileri yolun en büyük MSS'i. | RFC 3449 §?; RFC 1191 / RFC 8899 | YOK. Kod yolu `unsafe` gerektiriyor mu araştırılacak (§3 K3). | — |
| A3 | Yerel kuyruk geri basıncı (TSQ mantığı): taşıma katmanının sürücü kuyruğuna basabileceği bekleyen veriye sert tavan. | RFC 3449 §? | Kodda var, doğrulandı (okuma): hat modeli kendi baytlarımızı 2 ms'lik hat süresinin üstünde bırakmaz; diğer görevlerin baytı `line_raise_backlog`. | `pacer.rs` `line_is_open`, `allowance` |
| A4 | Çıkış kuyruğunda saf ACK/SACK önceliği. | RFC 3449 §? | Düzeltildi: bütçeli ACK dar yukarı yönde veriye en çok bir kez yol verir (önce süresiz). | `554e5e90`; `tests/ack_uplink_yield_once.rs` |
| A5 | Kurtarma ACK'i kuyruk atlar; bekleyen eski kopya ACK'ler geçersiz/silinir. | RFC 3449 §? | Yapı gereği sağlanıyor (okuma): ACK emisyon anında güncel durumdan kurulur, uygulamada bekleyen ACK kuyruğu yok. Çekirdek kuyruğuna girmiş ACK geri alınamaz. | `receiver.rs` emisyon yolu |
| A6 | Pacing hızı dinamik (cwnd / srtt), uç cihazda. | RFC 3449 §? | Kodda var. Profil yolunda hız LineGuard tavanı (`cc_feedback_cap`), BBR hızı okunmaz (gerekçe: BtlBw 12,5 kB/s hatta 3,9 kB/s okur). | `sender.rs` oran uygulaması; `rate.rs` |
| A7 | Sırasızlık/paylaşımlı darboğazda d paketlik ACK'te cwnd artışı d/2 ile sınırlı. | RFC 3449 §?; RFC 3465 | Doğrulanmadı (yalnız akıl yürütme): profil yolunda BBR penceresi kullanılmıyor; BBR büyümesi ACK sayısına bağlı değil. Denetimde kodla gösterilecek. | — |
| A8 | ACE: alıcı son 1 RTT'deki paketlerden göndericinin cwnd'sini tahmin edip R üst sınırını korur. | RFC 3449 §? | Gönderici tarafı B3 ile karşılanıyor (pencere ≥ 2 R). Alıcı tarafı ACE yok; tel değişikliğiyle açık bildirim (K2) yedek ihtiyacını belirler. | `10fcc4f0` |
| A9 | Ara cihaz ACK filtrelemesine dayanıklılık (çift katmanlı seyreltmede "ağ koptu" denmez). | RFC 3449 §? | Düzeltildi: bitmap tekrarı 2 → 3. Bilgi sınırı: 3 aralığın seq'i 496 biti aşarsa en eski kısım raporlanamaz. | `87cdd389`; `ack_bitmap_return_loss` |
| A10 | Alıcıda göndericinin CC durum makinesini tahmin eden WPM kurulmaz; açık sinyalizasyon. | RFC 3449 §? | Uyumlu (alıcıda WPM yok). Açık sinyalizasyon K2 ile gelecek. | — |

### B. Adaptif ACK seyreltme / sıkıştırma — 10 mekanizma

| # | Kural | Köken | Durum | Kanıt |
|---|---|---|---|---|
| B1 | Hacim/zamanlama ayrı: ACK yalnız kredi açar, gönderim tetikleyicisi değildir; pacer R paketlik krediyi yayar; GSO/TSO pacing'e bağlı. | RFC 3449 §?; RFC 5690 | Düzeltildi: uçuş kabulü `W = max(r·T, ∫_{t−T}^{t} r)`; kesmede duruş yok. Mikro-burst: hat modeli kapısı tek datagram (çift kipi 2). | `10fcc4f0`; `sender::cc_integral_tests` |
| B2 | ABC: cwnd onaylanan bayta göre büyür. | RFC 3465 | Kodda var: `cc/bbr.rs` `cwnd += bytes_acked`. | okuma |
| B3 | `1 ≤ R ≤ min(cwnd/2, J)`; RTT başına ≥ 2 ACK; küçük pencerede R = 1; J sabit üst sınır. | RFC 5690; RFC 3449 | Gönderici tarafı düzeltildi: ufuk `T = feedback_ns + hold_max + rtprop` (pencere başına ≥ 2 bekletme). R'nin açık sınırı (J, R = 1) tel değişikliğine (K2) bağlı. | `10fcc4f0` |
| B4 | Kayıpta ilk 3 sırasız anında, sonrası seyreltik SACK. | RFC 5690; RFC 5681 | SAHİP DÜŞÜRDÜ (2026-11-29: "#4 optimizasyonu boşver"). | — |
| B5 | Tek SACK bloğunda alıcıda ≥ 3 sıradışı görülünce 3 DupACK beklemeden hızlı yeniden iletim. | RFC 6675 / RFC 8985 | Kodda var: `packet_threshold_lost(seq, la, k)` tek bitmap ACK'te çalışır; k sönümle 3'e döner. | `ee91727d` (sönüm); `loss.rs` |
| B6 | İleri kayıpta cwnd düşer, R değişmez; yalnız RTO'da R ≤ 2. | RFC 5690 | Alıcının kadansı kayıptan bağımsız (bütçe). "RTO'da R ≤ 2" gönderici→alıcı bildirimi ister → K2. | — |
| B7 | Dönüş yolu tıkanıklığı üç katman: (1) ACK'te ECN-CE, (2) OWD gradyanı, (3) ACK kaybı. | RFC 3168; RFC 5690 | (2) ve (3) var: `7351bc17`, `1fc95c27`, `c63e5752`, `f1ba9fd7` (P4; f1ba9fd7 yeniden incelenmedi). (1) yok: soket katmanı K3, ileri yol yankısı K2. | `return_path.rs`, `line_guard.rs` |
| B8 | R güncellemesinde stop-and-wait; GRO/LRO ile atlanan ACK için Skipped-ACK bayrağı. | RFC 5690; draft-ietf-quic-ack-frequency | YOK → K2. | — |
| B9 | max_ack_delay: R dolmasa da ACK bundan uzun bekletilmez; kronik sırasızlıkta kısa reordering_window. | RFC 9000 §13.2.1; RFC 9002 §6.2.1; RFC 8985 §6.2 | Gönderici tarafı düzeltildi: PTO'nun `max_ack_delay`'i eşin bütçeli bekletmesi. Sırasızlık sönümü var. Alıcı tarafı üst sınır = bütçe tavanı (8,6 s); açık bildirim K2. | `1cf54a48`, `ad07d8b6`, `ee91727d` |
| B10 | Window Update / Window Probe / Keep-Alive R sayacına takılmadan anında. | RFC 9293 / RFC 1122 | Bu motorda karşılığı yok (akış penceresi yok; heartbeat oturum yoluna bağlı değil). PTO probu bütçe dolu kovada bir sonraki varışla ACK alır (okuma, ölçülmedi). | — |

---

## 3. Kararlar

### Onaylı (sahip, 2026-11-30)

- **K1 — Doğru PTO, ACK'e bağlı yaklaşım.** Kaybolan paketin hızlı kurtarılması için körlemesine
  yeniden iletim (yedeklilik) politikası AÇILMAZ; PTO eşin bekletmesini içeren RFC 9002 biçimidir.
  Sonuç: ölçülen `dosya2` gerilemesi (§6) kabul edilmiş bedeldir.
- **K2 — Tel değişikliği onaylı**, uygulamadan önce mimari etki, uyumluluk, kodlayıcı/çözücü
  simetrisi ve durum makinesi etkileşimi değerlendirilecek; bir yeri yaparken başka yer kırılmaz.
  Önerilen içerik (2026-11-29, ayrıntısı planlama evresinde kesinleşir):
  - Yeni ACK türü `0x17` = `0x15` + 3 B: `flags u8` (bit0 Skipped-ACK, bit1 R güncellemesi
    uygulandı), `ce_count u8` (ECN-CE birikimli, mod 256), `r_epoch_echo u8`. Başlık 17 → 20 B;
    datagram tavanı 129 B kalır, bitmap 62 → 59 B (496 → 472 seq).
  - Göndericiden alıcıya `0x18 ACK_PARAM`, 8 B: `type u8 · r_epoch u8 · ack_ratio_R u16 ·
    cwnd_pkts u16 · max_ack_delay u16 (256 µs)`; yalnız R değişince ileri yolda; kaybolursa
    alıcı ACE'ye düşer.
  - İkisi de CAPS yetenek anlaşmasıyla; eski uçta bugünkü baytlar aynen. Spec'e sahibin tarihli
    kararı olarak YAMA KAYDI ile (CLAUDE.md §3).
  - Kapattığı kurallar: B3 açık sınır, B6, B8, B9 açık bildirim, B7 ileri ECN yankısı.
- **K3 — DF/PMTUD ve ECN için önce `unsafe`'siz yol araştırılır.** Güvenli Rust tercih;
  `unsafe` yalnız güvenli seçenek yoksa ya da kontrollü ölçüm kabul edilemez bedel gösterirse.
  Güvenlik sözleşmesi, gerekçe ve değişmezler açıkça yazılır. (Ön bulgu: `socket2` 0.6.4 kilit
  dosyasında yalnız dolaylı bağımlılık; `set_tos` güvenli; DF ve gelen CE okuma için güvenli yol
  doğrulanmadı.) Yanıt "hayır" ise sahip `unsafe`'i kabul ediyor (2026-11-30 mesajı).
- **K4 — Ölçüm boşluğunda gerçek hız düşüşü (e2) network calculus modeliyle uygulanacak.**
  Kapsam (2026-11-30 raporundaki öneri, aynen): ölçümsüz ACK'lerin teslim hızını güvenli alt
  sınır olarak kullanmak. Sorun: ACK'ler ölçüm taşımazken gerçek hat yarıya düşünce koruma ancak
  iki ölçümsüz ACK'ten sonra (≈ 17 s) devreye giriyor, kuyruk `(R − C)·t` büyüyor. Kısıt: başka
  davranışı (ölçüm sürerken) değiştirmemek; gerileme §8 ölçütleriyle ölçülür.

### Daha önceki, süren sahip kararları (değişmedi)

- Tel düzeni K2 dışında sabit; dönüş ACK bütçesi %25 sabit; V2 varsayılanı ve PTT/metin davranışı
  sabit (PTT P0'da kapı değil: sahip "PTT'yi boşver, transport önce").
- A1 main'e / PoC adayına girmez; merge ve PR sahip onayıyla.
- Alarm commit'i `47badba4` park; eşikleri değiştirme.
- #4 (B4) düşürüldü.

### Bekleyen (sahip kararı gerekecek)

- `87cdd389` (A9 tekrar 3) sahibin ön-kayıtlı ölçütüyle bir kez çelişti
  (`h_random_loss_probe_timeline`, 129 ms); sonraki koşularda (B1/B3 ile) geçti. Kalıcılık
  tam takımda yeniden teyit edilecek.
- `f1ba9fd7` (P4 düzeltmesi) adversaryal yeniden incelemeden geçmedi.

---

## 4. Protokol değişmezleri (P0 ile ilgili)

- CLAUDE.md INV-RATE-1 (2026-11-11 metni + 2026-11-16 profil istisnası): loss pacing hızını
  düşürmez; profil yolunda uçuş tavanı recovery_window ile sınırlanmaz.
- INV-FEC-1, INV-ENGINE-SOC (transport AEAD/anahtar tutmaz), ADR-05 (varint yok), ADR-01 (unsafe
  minimum), ADR-17 (deterministik, RNG yok), SR-AUDIT-001 (sınırlı bellek).
- Uçuş kabulü (profil yolu): `W = max(r_şimdi·T, ∫_{t−T}^{t} r(s) ds)`,
  `T = feedback_ns + hold_max + rtprop`; burst `cc_window`'dan (r·T), hız LineGuard tavanından.
- PTO: `srtt + max(4·rttvar, kG) + max(cfg.max_ack_delay, budgeted_ack_hold_max_ns(dönüş))`.
- Kuyruk kanıtı yalnız ölçüm geçerliyken (aralık kipi, ölçümsüz ACK yok, bütçe yok, yoklama yok).
- Bütçeli ACK dar yukarı yönde veriye en çok bir kez yol verir.
- Bitmap: her seq `BITMAP_REPEAT` (3) ardışık ACK'te; tavan 496 seq; taban yalnız ilerler.
- Yoklama kuyruğu hat değişmediyse `PROBE_QUEUE_NS` ile sınırlı; hükme dek taban tavana dönülür.

---

## 5. Uygulama durumu (commit'ler, `061a38d6..5c5b39b4`)

| Commit | Ne | Not |
|---|---|---|
| `8f4f1834` | İZ-ÖZET deterministik "bit aynı" kanıt aracı (test) | gece iş akışı |
| `a4081b2d` | ACK çerçevesi kurulurken `BTreeSet::range` paniği kapandı | gerçek hata |
| `a39a6379` | Bitmap geçmişine eşit `largest` yazılmaz | |
| `6567077d` | S2a: bekletme tavanı ve ufuk tek saf fonksiyonda | davranış aynı |
| `7351bc17` `1fc95c27` `c63e5752` `f1ba9fd7` | P4: dönüş ACK kaybı sınıflayıcısı, OWD kestiricisi, KESİN kayıpta yukarı hüküm yok, OWD basamağı | f1ba9fd7 incelenmedi |
| `829f0237` | A1 k oranı | davranış aynı |
| `87cdd389` | A9 bitmap tekrarı 3 | `BITMAP_REPEAT` pub |
| `10fcc4f0` | B1 integral kabul + B3 iki çevrimli ufuk | A1 tavanına dokunur |
| `1cf54a48` | B9a PTO + kuyruk kanıtı (ilk biçim) | |
| `554e5e90` | A4 en çok bir kez yol ver | |
| `ad07d8b6` | Kuyruk kanıtı hat modeli çıkışı + ölçülen q; geçerlilik kapısı | |
| `5c5b39b4` | Test alanı temizliği (clippy) | |

Geri alınanlar (dalda revert commit'leri): S1a ölçüm rejimi (3 incelemede ret), S1b teşhis
sayaçları (kapsam aşımı: ürün testini değiştiriyordu).

---

## 6. Deneyler ve sonuçlar (ham sayılar)

Profil: ileri 12 500 B/s, dönüş 62 B/s, tek yön 300 ms, ileri %20 kayıp, bitmap ACK, bütçe %25.

1. **A1 duruş izi** (ee91727d, geçici iz): 6,54 s'de LineGuard hızı 12 500 → 6 248; tavan
   76 676 B; 14,19 s'de uçuşta 76 616 B, 86 B'lık PTT sığmadı; 14,73 s'ye dek duruş. Kök: tavan =
   güncel hız × T. → B1.
2. **PTO** (starved_line_sim, kayıpsız, 600 birim): taban PTO 2,07 s < en büyük ACK aralığı 5,63 s;
   PTO vadesi 26 238 kez, 2 prob, 7 iptal. B9a sonrası taban PTO 10,64 s, prob 0.
3. **Doğru PTO tek başına**: ürün hücrelerinde `dosya2` 6,54 → 13,36 s (iki hücre).
4. **A9 tekrar 3 tek başına** (`olc.sh tam`, f1ba9fd7'ye karşı): `S0B-SIRASIZ` kapsam boşluğu
   1 881 → 584, gereksiz yeniden iletim 411 → 197, ortalama ACK 85,6 → 89,7 B; ürün kuyruk düşüşü
   0 → 0; start_budget_sim bayt aynı; yeni kırmızı yalnız `h_random_loss_probe_timeline` (129 ms).
5. **S13/S14** (önceki tur, 6567077d tabanı, 63 ortak start_budget satırı): kuyruk düşüşü
   384 → 387, dosya toplamı 1 804,2 → 1 808,5 s (61 biten), bitmeyen 2 → 2. Önceki turda yalnız
   PTT ölçütüyle reddedilmişti. Ürün `düşüş-dosya-sırasında` PTT tepesi (4,1–5,3 s) değişmedi.
6. **Tam takım, 554e5e90** (`tur1-tam`): yeni kırmızı yalnız `bitmap_stays_live_under_return_ack_loss`
   (sonra koşullandırıldı); ürün kuyruk düşüşü her hücrede 0; dürüst dosya 7,69 → 7,40 s; gerçek
   10 000 dosya 11,57 → 13,69 s, gerçek 6 250 14,58 → 16,37 s; `dosya2` 6,54 → 12,5 s.
7. **Kuyruk kanıtı ikinci biçim, ürün** (`olc.sh urun`, kapıdan önce): `dosya2` 12,7 s (değişmedi
   → gerileme kuyruk sonu değil); gerçek 6 250 dosya 15,25 s; kuyruk düşüşü 0.
8. **e2** (starved_line_sim, 8–19 s ölçümsüz ACK, gerçek 12 500 → 6 250): TABANDA DA kuyruk 2,99 s,
   kuyrukta düşme 117, hız tahmini 26,65 s'de 6 251. Kapısız kuyruk kanıtı 117 → 128 ve kırmızı;
   kapıyla taban gibi. → K4.
9. **k**: `k = 12 500 · 81 / (62 · 1 228) = 13,298`.

## 7. Reddedilen hipotezler ve kanıtı

- "Ürün PTT kırmızısının (düşüş-dosya-sırasında) kaynağı A1 tavan duruşu": S13 ve S14 PTT tepesini
  üç tohumda değiştirmedi (§6.5).
- "Uçuş tavanına kuyruk gecikmesi eklemek (rtt = rtprop + queue_delay) duruşu kaldırır": etkisiz;
  kuyruk ölçüye duruştan SONRA giriyor (iz §6.1); tohum 2'de PTT > 1 s 82 → 191; geri alındı.
- "S14 transport metriklerinde ağı boğar (kuyruk düşüşü × 3,4)": YANLIŞ, geri çekildi — dosyalarda
  fazladan 50 satır vardı; ortak 63 satırda 384 → 387.
- "Erken PTO sahte ve zararsızdır, kaldırmak yalnız kazandırır": erken PTO fiilen körlemesine
  yeniden iletimdi; kaldırınca `dosya2` iki katına çıktı (§6.3); K1 bu bedeli kabul etti.
- "Kuyruk kanıtı `dosya2`'yi kurtarır": hayır (§6.7); gerileme kayıp kurtarma gecikmesi
  (bir sonraki ACK), kuyruk sonu değil.
- "Kuyruk kanıtı ölçüm boşluğunda da güvenlidir": hayır, e2'yi bozdu (§6.8) → kapı.
- "A9 ardışık çift ACK kaybında boşluğu her koşulda sıfırlar": hayır; 3 aralığın seq'i 496'yı
  aşınca bitmap tel tavanında kırpılır (6 250 hatta, B1/B3 sonrası 254 boşluk).

## 8. Yeniden üretim

Ağaç başına ayrı hedef dizini, tek cargo süreci (makine kuralı), `CARGO_BUILD_JOBS=2`.

```sh
export CARGO_TARGET_DIR=<ağaca özel hedef dizini>
export CARGO_BUILD_JOBS=2
# "urun" ölçümü (lib + start_budget_sim + ürün hücreleri):
cargo test --release --locked --no-fail-fast -p adaptive-transport --lib --test start_budget_sim -- --nocapture > test.txt 2>&1
cargo test --release --locked --no-fail-fast -p kama-integration --test asym_product_outcome -- --nocapture >> test.txt 2>&1
# "tam" ölçüm (kabul):
cargo test --release --locked --no-fail-fast -p adaptive-transport -p client-core -p kama-integration -- --nocapture > test.txt 2>&1
# ayıklama:
grep "ÜRÜN-SONUÇ" test.txt > urun.txt
grep -E "^(BAŞLANGIÇ-SİM|SİM )" test.txt > sbs.txt
grep "\.\.\. FAILED" test.txt | sort -u > failed.txt
# kapılar:
cargo fmt --all -- --check
cargo clippy --locked -p adaptive-transport -p client-core --all-targets --all-features -- -D warnings
```

Kıyas kuralları: start_budget_sim satırlarını yalnız ORTAK etiketler üzerinden topla (bazı
koşularda fazladan satır vardır, §7). start_budget_sim kaybı sıralı LCG: tek hücre farkı düzenek
etkisi olabilir; birim tohum, karar toplamla. `ack_ref_wire_size_link_profile` gerçek saatli ve
oynak. Taban kırmızı listesi (f1ba9fd7 öncesi `olc.sh tam`, 12 test):
`all_lost_ptt_bundle_within_the_1s_bound`, `a_queue_drop_hidden_in_the_first_window_is_not_closed`,
`b_real_capacity_drop_is_detected_and_the_queue_drains`,
`d2_queue_overflow_still_converges_and_stops_overflowing`,
`d4_a_full_small_fifo_is_detected_and_stops_overflowing`,
`drop_and_recovery_are_followed_within_two_and_three_acks`, `gate_forward_fixed_return_delay_varies`,
`gate_rate_drop_then_recovery_in_one_session`, `gate_real_10000_declared_12500`,
`gate_real_6250_declared_12500`, `measure_rate_drop_during_file_transfer`,
`text_receipt_ptt_and_file_all_progress_on_the_asymmetric_line`.

Başlıca senaryolar: `tests/starved_line_sim.rs` (`b9a_no_pto_probe_while_budgeted_acks_arrive`,
e2), `tests/ack_bitmap_return_loss.rs` (`S0B-SIRASIZ` matrisi), `tests/start_budget_sim.rs`,
`kama-integration/tests/asym_product_outcome.rs` (7 hücre).

## 9. Birikim listesi (P0 dışı, öncelik sırasıyla)

1. Gerçek 10 000 / 6 250 hatlarında dosya süresi uzaması (§6.6) — nedeni ölçülmedi; P0
   etkileşim doğrulamasında ilk bakılacak.
2. `dosya2` (K1'in bedeli) — yedeklilik politikası (FEC/kopya) ürün kararı.
3. OWD: tetik eşiğinin (2,08 s) altındaki dönüş gecikmesi değişimleri `lag − taban` kuyruk
   tahminine giriyor (güvenli yön: gereksiz bekleme).
4. P4 `f1ba9fd7` adversaryal inceleme.
5. PTT ve metin ürün hücreleri (sahip: transport'tan sonra).
6. Önceden kırmızı 12 test (§8).
