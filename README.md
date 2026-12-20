# Screen Stream

HP Android kirim layar, Windows nonton. Lewat relay server.

```
APK (Kotlin)  --H.264/WebSocket-->  server (Node)  --H.264/WebSocket-->  Viewer (Rust, Windows)
```

## 1. Server
Jalankan di hosting yang punya IP/port publik (contoh Wispbyte):

```
cd server
npm install
PORT=8080 node server.js
```
Alamat untuk app: `ws://IP:PORT` (atau `wss://domain` kalau ada TLS).

## 2. Build lewat GitHub Actions
Push folder ini ke repo GitHub (branch `main`). Tab Actions jalan sendiri.
Unduh artifact:
- `ScreenStream-apk` -> `app-debug.apk`
- `ScreenViewer-windows` -> `screenview.exe`

## 3. Pakai
1. Buka APK. Isi alamat server dan kode room. Tekan Mulai, izinkan share screen.
2. Buka `screenview.exe`. Isi alamat server dan kode room yang sama. Tekan Sambung.

Viewer juga bisa langsung sambung dari baris perintah atau shortcut:
`screenview.exe ws://IP:PORT 482913`. Server dan room terakhir diingat otomatis.
Klik dua kali pada gambar untuk layar penuh, Esc untuk keluar.

## Protokol
Biner: byte 0 = tipe (0 config SPS/PPS, 1 keyframe, 2 delta), sisanya H.264 Annex-B.
Teks dari server: `online`, `offline`, `key` (minta keyframe ke HP).

## Catatan
- Tanpa sandi. Kode room = satu-satunya pengaman. Pakai kode panjang dan acak.
- Video tidak terenkripsi kalau pakai `ws://`. Pakai `wss://` lewat reverse proxy bila perlu.
- Belum ada suara.
