# Katkı Rehberi / Contributing

LD FDPI'ye katkı sağlamak istediğin için teşekkürler.

## Geliştirme ortamı / Development setup

Gereksinimler:

- Windows 10/11 x64
- Node.js 20+
- Rust stable (MSVC)
- Go 1.24+
- Visual Studio Build Tools (C++ Desktop)
- WebView2 Runtime

Kurulum:

```powershell
npm ci
npm run check:rust
npm run dev
```

## Kod kuralları / Code guidelines

- Rust: `cargo fmt`, `cargo check` ve üretim kodunda `.unwrap()` / `.expect(` kullanma.
- Go (`engine-spoofdpi/`): `go test ./...` testlerini yeşil tut.
- React: mevcut Tailwind/fluent tasarım dilini ve TR/EN `src/i18n.js` eşliğini koru.
- Ağ/WFP/WinHTTP değişikliklerinde geri alma ve hata yollarını mutlaka yaz.
- Yeni bağımlılık eklemeden önce standart kütüphane/platform çözümünü değerlendir.

## Güvenlik kuralları / Security rules

Şunları **asla** commit etme:

- Minisign private key veya parolası (`*.key`, `.tauri/`, `.env`)
- Yerel sunucu veya dağıtım betikleri (`deploy/`, `site/`, `*.bat`)
- Kişisel `.conf`, log, token, IP listesi
- Derleme çıktıları (`src-tauri/target/`, `node_modules/`, `release/`, `dist/`)

## Test

```powershell
node scripts/sync-version.cjs --check
npm run check:rust
node scripts/cargo.js test --lib
cd engine-spoofdpi && go test ./... && cd ..
npm run build
npm test
npm run tauri -- build
```

Ağ/WFP değişikliklerini izole VM veya ayrı test cihazında doğrula. Ana makinede doğrulanmamış kernel/network değişikliği yayınlama.

## Pull Request

- Küçük ve tek konulu PR aç.
- Değişikliğin nedenini ve test ortamını yaz.
- UI değişikliği varsa ekran görüntüsü ekle.
- Güvenlik açığı içeren bir konu varsa PR yerine `SECURITY.md` sürecini kullan.

## Commit mesajları

```text
feat: ...
fix: ...
docs: ...
refactor: ...
test: ...
chore: ...
```

## Lisans

Katkılar [MIT Lisansı](./LICENSE) altında kabul edilir.
