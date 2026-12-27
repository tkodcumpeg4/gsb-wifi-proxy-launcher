# Kullanım sayacı (Zorven Worker)

`worker.js`, `POST /ping` ile gelen kimliksiz sinyalleri sayar ve `GET /` adresinde parolalı
bir sayfada gösterir. Yalnızca toplamları `env.KV`'de, ayda bir kayıt olarak saklar.

Test: `node --test gsb-gateway/counter/worker.test.mjs`

## Yayınlama

Zorven Pro planı, owner/admin rolü, doğrulanmış e-posta ve `workers:write` kapsamlı bir API
anahtarı gerekir.

1. Panelde Secret Vault'a `GSB_STATS_PASSWORD` adıyla uzun, rastgele bir parola ekle.
2. Panelde kalıcı bir **HTTP tüneli** oluştur. Adı proxy kayıtlarında ya da TLS'te görülebilir;
   uygulamayı ele vermeyen sıradan bir ad seç. Worker KV'si site türünde çalışmaz, tünel şarttır.
3. Dosyayı yayınla (klasörü değil; klasör verilirse README ve test de herkese açılır):

   ```powershell
   $env:ZORVEN_API_TOKEN = Read-Host "API anahtari"
   ```

   ```powershell
   zorven worker deploy gsb-gateway/counter/worker.js --name gsb-sayac --tunnel TUNEL_ADI --mode always --secret STATS_PASSWORD=GSB_STATS_PASSWORD
   ```

4. Dene. Bu komut gerçek bir sinyal olarak sayılabilir; 204 beklenir:

   ```powershell
   zorven worker test gsb-sayac --method POST --path /ping --body '{\"v\":\"1.4.0\",\"os\":\"windows\",\"month\":false,\"new\":false}'
   ```

5. `control/usage_count.go` içindeki `usageCountURL`'e `https://TUNEL_ADRESI/ping` yaz ve
   uygulamayı derle. Sayıları `https://TUNEL_ADRESI/` adresinde gör (kullanıcı adı `admin`).

## Bilinmesi gerekenler

- Tünelde ziyaretçi girişi, tarayıcı doğrulaması ve IP başına sıkı hız sınırı açma: sinyaller
  tarayıcıdan gelmez ve aynı üniversite proxy'sini kullanan herkes aynı IP'den görünür.
- Tünelin istek kayıtları proxy çıkış IP'sini tutabilir; saklama süresini kısa tut.
- KV'de atomik artırma belgelenmediği için aynı anda gelen iki sinyal bir sayılabilir. Sayılar
  yaklaşıktır, sahte istekle de şişirilebilir.
