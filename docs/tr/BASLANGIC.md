# CircuitCraft ile başlangıç (öğrenci rehberi)

CircuitCraft; devre şeması çizme, devreyi benzetme (simülasyon) ve ileride baskı
devre kartı (PCB) tasarlama için açık kaynaklı bir programdır. Bu rehber, programı
ilk kez kullanan öğrenciler için hazırlanmıştır. Her alıştırmanın sonunda
programın vermesi gereken sayılar yazılıdır; kendi sonucunuzu bunlarla
karşılaştırın.

> Bu rehberdeki iki örnek betik (`examples/scripts/`) otomatik testlerle her
> sürümde yeniden çalıştırılır; burada yazan sayılar programın gerçek
> çıktısıdır.

## 1. Kurulum

1. Rust araç zincirini kurun: <https://rustup.rs> (Windows, macOS, Linux).
2. Proje klasöründe masaüstü uygulamasını başlatın:

   ```sh
   cargo run --release -p circuitcraft
   ```

İlk derleme birkaç dakika sürer; sonraki açılışlar hızlıdır.

## 2. Dili Türkçe yapmak

* Bilgisayarınızın dili Türkçe ise program kendiliğinden Türkçe açılır.
* Değilse sağ üstteki **dil** kutusundan **Türkçe**'yi seçin.
* Programı her zaman Türkçe açmak için ortam değişkeni de kullanılabilir:

  ```sh
  # Linux / macOS
  CIRCUITCRAFT_LANG=tr cargo run --release -p circuitcraft
  # Windows (PowerShell)
  $env:CIRCUITCRAFT_LANG="tr"; cargo run --release -p circuitcraft
  ```

## 3. Ekranı tanıyalım

![Türkçe arayüz](../screenshots/desktop-tr-schematic.png)

| Bölge | Ne işe yarar |
|---|---|
| Üst araç çubuğu | Geri al / Yinele, direnç, kondansatör, diyot ve toprak ekleme |
| **Proje** (sol) | Bileşenler, düğümler (net) ve kart bilgisi |
| **Şema / PCB / Osiloskop / Bode** sekmeleri | Devre çizimi, kart, zaman grafiği, frekans grafiği |
| **Simülasyon** (alt) | Çalışma noktası, bitiş zamanı, geçici durum (▶) ve AC taraması düğmeleri (fareyle üzerine gelince adı görünür) |
| **Yapay Zekâ Ajanı / MCP** (sağ) | Komut konsolu: her işlem bir komutla da yapılabilir |
| Alt kayıt satırı | Çalışan komutlar ve hata mesajları |

Önemli fikir: programdaki **her işlem bir komuttur** (`schematic.add_component`,
`sim.run_tran` ...). Düğmeye basmak ile konsola komut yazmak aynı sonucu verir.

## 4. Alıştırma 1: RC alçak geçiren süzgeç (geçici durum)

Program açıldığında hazır örnek devre yüklüdür: 5 V basamak kaynağı **V1**,
**R1 = 1 kΩ** ve **C1 = 1 µF**.

1. Alttaki **Bitiş zamanı (ms)** kutusuna `5` yazın.
2. ▶ düğmesine (**Geçici durum analizini çalıştır**) basın.
3. **Osiloskop** sekmesine geçin.

![Osiloskop](../screenshots/desktop-tr-scope.png)

**Beklenen sonuç:** zaman sabiti τ = R·C = 1 ms. Kondansatör gerilimi

v(out)(t) = 5 · (1 − e^(−t/τ))

formülüyle yükselir; t = 1 ms anında yaklaşık **3,16 V** (son değerin %63'ü),
t = 5 ms anında ise yaklaşık **4,97 V** olur.

**Soru:** R1'i 2 kΩ yaparsanız 1 ms anındaki gerilim ne olur? Konsola şunu
yazıp (Enter) simülasyonu tekrarlayın:

```
schematic.set_value {"ref": "R1", "value": "2k"}
```

## 5. Alıştırma 2: Frekans cevabı (AC analizi, Bode)

Aynı devrede alttaki ▶'nin yanındaki düğmeye (**AC taraması 1 Hz – 1 MHz**)
basın ve **Bode** sekmesine
geçin. Grafik, çıkış genliğini desibel (dB) cinsinden frekansa göre gösterir.

Kesim frekansı: f_c = 1 / (2π·R·C) ≈ **159 Hz**.

Aynı analizi komutla da yapabilirsiniz (`examples/scripts/rc_lowpass_ac.json`):

```sh
cargo run -p circuitcraft-cli -- run examples/scripts/rc_lowpass_ac.json
```

**Beklenen sonuç:**

| Frekans | Genlik | Faz |
|---|---|---|
| 10 Hz | −0,02 dB | −3,6° |
| 100 Hz | −1,45 dB | −32,1° |
| 1 kHz | −16,1 dB | −81,0° |
| 10 kHz | −36,0 dB | −89,1° |

Frekans 10 kat artınca genlik yaklaşık 20 dB düşer (birinci dereceden süzgeç).

## 6. Alıştırma 3: Yarım dalga doğrultucu (diyot)

Bu devre `examples/scripts/half_wave_rectifier.json` dosyasındadır:
10 V tepe, 50 Hz sinüs kaynağı → diyot **D1** → **C1 = 100 µF** ve
**R1 = 1 kΩ** (yük).

```sh
cargo run -p circuitcraft-cli -- run examples/scripts/half_wave_rectifier.json
```

**Beklenen sonuç:**

* Çıkışın tepe değeri yaklaşık **9,27 V**: girişin 10 V'u eksi diyot
  üzerindeki yaklaşık 0,73 V'luk gerilim düşümü.
* Kondansatör iki tepe arasında yük üzerinden boşalır; çıkış yaklaşık
  **8,0 V**'a kadar iner. Dalgalanma (ripple) ≈ 1,26 V.

**Sorular:**

1. C1'i 470 µF yaparsanız dalgalanma nasıl değişir? (`"value": "470u"`)
2. Dalgalanmayı yaklaşık olarak V_tepe / (f · R · C) formülüyle hesaplayıp
   simülasyonla karşılaştırın.

## 7. Komut konsolunu kullanmak

Sağdaki konsola `komut {json}` biçiminde yazılır, Enter ile çalıştırılır:

```
document.new {}
schematic.add_component {"kind": "voltage_source", "source": {"type": "dc", "value": 5}}
schematic.add_component {"kind": "resistor", "value": "4.7k"}
schematic.add_component {"kind": "resistor", "value": "10k"}
schematic.add_component {"kind": "ground"}
schematic.connect {"a": "V1.1", "b": "R1.1", "net": "in"}
schematic.connect {"a": "R1.2", "b": "R2.1", "net": "out"}
schematic.connect {"a": "R2.2", "b": "GND1.1"}
schematic.connect {"a": "V1.2", "b": "GND1.1"}
sim.run_op {}
```

Bu bir gerilim bölücüdür. **Beklenen sonuç:** v(out) = 5 · 10 / (4,7 + 10)
≈ **3,40 V**, kaynaktan çekilen akım ≈ 0,34 mA. Referans adları (R1, R2,
GND1 ...) eklenme sırasına göre kendiliğinden verilir.

**Kullanılabilir komutlar** başlığını açınca tüm komutlar Türkçe
açıklamalarıyla listelenir. Hatalı komutlarda hata türü Türkçe gösterilir
(örneğin "geçersiz parametre"); ayrıntı metni şimdilik İngilizcedir.

## 8. Bilinen sınırlamalar (bu sürüm)

* Şema üzerinde fareyle kablo çekme henüz yok; bağlantılar komutla
  (`schematic.connect`) yapılır.
* PCB sekmesi henüz yalnızca kart bilgisini gösterir.
* Diyot modeli yalnızca IS ve N parametrelerini destekler.
* Simülatörün sonuçları ngspice ile karşılaştırılarak doğrulanır; yine de
  ödevlerde sonuçları elle hesapla karşılaştırmak iyi bir alışkanlıktır.

## Sözlük

| Türkçe | İngilizce (komutlarda) |
|---|---|
| Direnç | resistor |
| Kondansatör | capacitor |
| Bobin | inductor |
| Diyot | diode |
| Gerilim kaynağı | voltage_source |
| Toprak | ground |
| Düğüm | net |
| Çalışma noktası | operating point (`sim.run_op`) |
| Geçici durum analizi | transient (`sim.run_tran`) |
| DC tarama | DC sweep (`sim.run_dc`) |
| AC analizi | AC analysis (`sim.run_ac`) |
