# HUB-DEPLOY — kurulum kanıt kaydı (2026-12-03)

`KM-DEPLOY-TDD-001` v0.5 §10 testlerinin gerçek VPS'teki ilk koşumu. Y3 Done ölçütü: T-DEP-0, 1, 2, 5, 6, 6b, 9
yeşil + laptoptan `probe`. Ölçülmeyen her satır açıkça işaretlidir.

## Ortam

| | |
|---|---|
| Sunucu | Hosting Dünyam, İstanbul; VMware ESXi; Ubuntu 24.04.5 LTS, çekirdek 6.8.0-149; 3 vCPU / 4 GB / 40 GB |
| Adres | `193.111.78.51:47000/udp` |
| İmaj | `ghcr.io/roftcore-tech/kama-hub:a858f3f`, `sha256:bb899e318e384702d393f81351e075a165f11dc972b52c2b799c3cfb28e5b559` (476 785 B) |
| Docker | docker.io 29.1.3, compose 2.40.3 (`docker-compose-v2` paketi — bkz. Sapmalar 1) |
| Dosyalar | `compose.yml`, `Makefile`, `kama-hub.service` repodakiyle sha256 özdeş (`origin/main` 6c45eb4c) |
| Provisioning | `kama-provision init --devices alice,bob --probe --hub 193.111.78.51:47000`; sunucuya yalnız `hub.json` |

## Sonuçlar

| ID | Ölçüm | Sonuç |
|---|---|---|
| T-DEP-0 | `systemd-analyze verify` uyarısız; `systemctl cat kama-hub` = repo dosyası (sha256 `ed04ee47…`) | GEÇTİ |
| T-DEP-1 | İlk root girişi 22:09:57 UTC → `hub listening` 22:22:31 UTC = 12,6 dk (GHCR girişi beklemesi dahil). `probe` (Hasan'ın laptopu, `device-probe.json`): `bind ok rtt=20 ms · heartbeat 3/3`, çıkış 0 | GEÇTİ |
| T-DEP-2 | `systemctl reboot`; dışarıdan 200 ms'de bir yoklama: cevapsız süre 23,4 s (hedef ≤ 60 s) | GEÇTİ |
| T-DEP-3 | Bağlı düğüm YOKKEN `make deploy TAG=673dff6`: dışarıdan kesinti 0,7 s. İki düğüm bağlıyken koşulmadı | ÖLÇÜLMEDİ (düğümlü hâli) |
| T-DEP-4 | `make rollback`: komut 10,3 s, dışarıdan kesinti 0,7 s, `a858f3f` çalışıyor | GEÇTİ |
| T-DEP-5 | `sudo nmap -sS -p- 193.111.78.51` (Hasan): 65533 filtered, `22/tcp open`, `113/tcp closed`. Sunucuda 113 için kural ya da dinleyici yok (`iptables-save`, `ss -lnt`) → RST yoldaki bir cihazdan. UDP: `probe` yeşil | GEÇTİ |
| T-DEP-6 | `hub.json` 65532:65532 0400; konteyner `user=65532:65532 ReadonlyRootfs=true CapDrop=[ALL] NetworkMode=host`; bu izinlerle başladı, `hub stats` akıyor, `probe` yeşil | GEÇTİ |
| T-DEP-6b | `deploy:deploy` 0600 + restart → hub başlamadı; log yalnız `config unreadable: /config/hub.json`; systemd yeniden denedi (NRestarts 3); izin geri alınınca kalktı | GEÇTİ |
| T-DEP-7 | 48 saat koşu başlamadı. İlk 14 saat (tek başına bilgi): konteyner log dizini 2,4 MB, bellek 268 KiB | ÖLÇÜLMEDİ |
| T-DEP-8 | İki telefon (Samsung = alice, Tecno = bob) bağlandı, TEXT iki yönde hub'dan geçti (paket yakalama: telefon → hub → telefon, doğrudan paket 0). Uygulamada içe aktarma ekranı olmadığı için dosyalar USB hata ayıklamayla kondu; 15 dk kullanıcı akışı ölçülmedi | KISMEN |
| T-DEP-9 | `docker kill`: 2,6 s'de yeniden dinliyor, NRestarts 4→5. Hub sürecine `kill -9`: 2,7 s, 5→6, çıkış kodu 137. İkisinde de `docker ps`'te tek konteyner | GEÇTİ |

Dış yoklama yöntemi (T-DEP-2/3/4): `hub-server probe`'un ilk CLIENT_BIND datagramı (81 B) yakalandı, ağın dışından
gönderildi, CHALLENGE cevabı (66 B) sayıldı. İmzalı tur değildir; yalnız "port iki yönde açık ve hub cevap veriyor"u ölçer.

## Sapmalar ve bulgular

1. **§3.3 paket adı.** `docker-compose-plugin` Ubuntu 24.04 deposunda yok; `docker-compose-v2` kuruldu.
2. **Hub SIGTERM'e tepki vermiyor** (scratch imajda PID 1). Her `systemctl restart/stop` 10 s bekleyip SIGKILL ile
   biter; journal'da `status=137` ve `Failed with result 'exit-code'`. Eski süreç bu sürede hizmet verdiği için
   dışarıdan kesinti 0,7 s'dir; `make rollback` 10 s sürer.
3. **`unattended-upgrades` hub'ı yeniden başlatır.** 2026-12-02 23:22:40 UTC'de paket güncellemesi Docker'ı yeniden
   başlattı; birim `Requires=docker.service` olduğu için hub da yeniden başladı (23:23:03). Bağlı telefon 3 s sonra
   yeniden bind oldu (`bind ok … epoch=1`, 23:23:06). Gösterim saatinde tekrarlanmaması için güncelleme penceresi
   sabitlenmeli ya da o gün kapatılmalı.
4. **§3.2 sudoers.** `make status` `deploy` ile `docker ps`'te `permission denied` verir; `systemctl enable --now`
   listede yok (root ile yapıldı). `deploy`, `journalctl` için `systemd-journal` grubuna eklendi.
5. **§3.2 SSH.** Root SSH girişi açık bırakıldı (işletme kararı); §3.2 kapalı ister.
6. **Tecno** ekran kapalıyken uygulamayı donduruyor (Transsion güç yönetimi); 48 saat koşusundan önce pil
   optimizasyonu kapatılmalı.

## Y3 / Y4 durumu

- **Y3:** Done listesindeki yedi test ve laptop `probe`'u yeşil.
- **Y4:** imaj registry'de, `make deploy` ve `make rollback` VPS'te çalışıyor; T-DEP-3'ün iki düğümlü ölçümü açık.
