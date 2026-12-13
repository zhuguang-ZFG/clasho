# Convia

AI ağ geçitlerini yönetmek ve yerel belgeleri okumak için Windows masaüstü çalışma ortamı. Ağ vekilliği askıya alınmış bir ürün hedefi olarak kalır. Bu depo bir **geliştirme kaynak anlık görüntüsüdür**, kurulabilir bir sürüm değildir.

[English](README.md) · [简体中文](README_ZH.md) · [繁體中文](README_ZH-TW.md) · [日本語](README_JA.md) · [한국어](README_KO.md) · **Türkçe** · [Русский](README_RU.md) · [Deutsch](README_DE.md) · [Değişiklik günlüğü](CHANGELOG.md)

## Durum

- **Doğrulandı:** bağımsız bir Windows x64 hata ayıklama tabanı açılır, tepsi girdisini gösterir ve geçici bir hesapta kurulup kaldırılır; belge okuyucunun tarayıcı modülü tek başına yapılan denetimlerde çalışır.
- **Aşama 0:** dört doğrulayıcı kapısının tamamı 2026-12-09 tarihinde aynı input lock kullanılarak geçti. P0-4 kapsamındaki üç plan denetimi hâlâ `unverified` durumunda: bağımsız yalnızca sistem vekilini devreye alma, AI dışı bir istemcinin vekile gerçekten ulaşması ve aynı vekil üzerinden bağlantının doğrulanması. Ek doğrulamalar bu bilgisayardaki onaylı yalıtılmış bir Windows VM'de yapılabilir; ikinci bir fiziksel bilgisayar gerekmez.
- **Pi önizlemesi:** gerçek Pi trafiğiyle yapılmış bir çalıştırma kaydı yok; `PI-PREVIEW` hâlâ `unverified`.
- **Teslim edilmedi:** Windows aday paketi, yönetilen NewAPI çalışma zamanı entegrasyonu, aynı pencerede okuyucu ve denetlenmiş herhangi bir kamu yararı sitesi check-in bağlayıcısı.
- **Askıda (2026-12-10):** ağ vekilliği ve kamu yararı sitesi check-in kapsam dışında; gezinme, durum ve ayar girişleri kaldırıldı.
- Prototipler, ekran görüntüleri ve denetim çalıştırmaları birer gösterimdir; ürün kabulü sayılmaz. Kapı raporu olmayan bir çalıştırma `unverified` sayılır.

## Ürün

Convia şu yüzeyleri tek bir Tauri penceresinde tutar:

- AI sağlayıcıları, jetonlar ve kullanım için çalışma tezgâhı;
- ağ vekili ve yönlendirme hedefleri (askıda, mevcut kapsam dışında);
- yönetilen NewAPI yaşam döngüsü ve tanılama;
- yerel PDF ve Markdown okumak için belge sayfası.

Sınır tek kurulum paketi, tek ana pencere ve tek tepsi girdisidir; sürekli çalışan hizmetleri uygulama sürer, ikinci bir arayüz açılmaz. Derin okuma (vurgu, not, alıntı, açıklama) askıya alındı: Zotero Reader aktarımı lisans gerekçesiyle kapatıldı, bu yüzden PDF sayfası temel ve salt okunur kalır. Buradan hiçbir belge ağa yüklenmez.

## Depo düzeni

- `src/` —— React/TypeScript işleme katmanı: çalışma tezgâhı, ayar grupları, tarayıcı belge okuyucusu.
- `src-tauri/` —— Tauri 2 ana makinesi: pencereler, tepsi, komutlar ve yerel dosya oturumları.
- `modules/document-reader/` —— tarayıcı derlemesinin kullandığı okuyucu paketi.
- `docs/superpowers/` —— yetkili şartnameler ve uygulama planları (Çince).
- `evidence/`, `validation/` —— kapı raporları ve çalıştırma günlükleri; rapor yoksa doğrulanmamıştır.

## Kaynaktan derleme

Gereksinimler: WebView2 içeren Windows 10/11, Node 20+, pnpm 10.12.3 ve Rust 1.95 (`rust-toolchain.toml`).

```sh
pnpm install --frozen-lockfile
pnpm dev            # Tauri geliştirme penceresi
pnpm dev:renderer   # yalnızca işleme katmanı, tarayıcıda
pnpm typecheck
pnpm test:unit
```

## Köken ve lisans

Convia, [CC Switch](https://github.com/farion1231/cc-switch) (MIT, Copyright (c) 2025 Jason Young) üzerine kurulmuş türev bir çalışmadır. Üst projenin adı, rozetleri, sponsor programı ve sürüm kanalları yazarlarına aittir; bu depo onlarla bağlantılı değildir, üst projenin sürümünü iddia etmez ve ikili dosya dağıtmaz. Convia'nın kendi değişiklikleri de aynı MIT lisansı altındadır —— `LICENSE` dosyasına bakın.

## Belgeler

- [Şartname dizini](docs/superpowers/specs/README.md) ve [teslim sözleşmesi](docs/superpowers/specs/2026-12-06-clasho-delivery.md).
- [Çalışma tezgâhı sözleşmesi](docs/superpowers/specs/2026-12-06-clasho-workbench.md) ve [yerel okuyucu sözleşmesi](docs/superpowers/specs/2026-12-06-clasho-native-reader.md).
- [Uygulama planları](docs/superpowers/plans/): 0. aşama, ilk Pi masaüstü önizlemesi, masaüstü okuyucu, kamu yararı sitesi check-in.
- Kapı kanıtları `evidence/` altındadır; raporu olmayan çalıştırma `unverified` sayılır.
