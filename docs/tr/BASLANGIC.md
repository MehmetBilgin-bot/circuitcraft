# CircuitCraft ile başlangıç (öğrenci rehberi)

CircuitCraft; devre şeması çizme, devreyi benzetme (simülasyon) ve baskı
devre kartı (PCB) tasarlama için açık kaynaklı bir programdır. Bu rehber, programı
ilk kez kullanan öğrenciler için hazırlanmıştır. Her alıştırmanın sonunda
programın vermesi gereken sayılar yazılıdır; kendi sonucunuzu bunlarla
karşılaştırın.

> Bu rehberdeki iki örnek betik (`examples/scripts/`) otomatik testlerle her
> sürümde yeniden çalıştırılır; burada yazan sayılar programın gerçek
> çıktısıdır.

## 1. Kurulum

Üç yoldan birini seçin. Öğrenciler için en kolayı 1. yoldur.

### Yol 1: Tarayıcıda, kurulum yok

<https://mehmetbilgin-bot.github.io/circuitcraft/> adresini Chrome, Edge veya
Firefox ile açın. Uygulama tarayıcının içinde çalışır; hiçbir şey kurulmaz.

* **Dosya → Kaydet** (Ctrl+S) devreyi bilgisayarınıza `.json` dosyası
  olarak indirir (genellikle *İndirilenler* klasörüne).
* **Dosya → Aç…** (Ctrl+O) bilgisayarınızdan bir `.json` devre dosyası
  seçmenizi ister.
* **Dosya → PDF olarak dışa aktar…** ve **Yazdır…** (Ctrl+P) şemayı ve
  malzeme listesini PDF olarak indirir; tarayıcının PDF görüntüleyicisinden
  yazdırabilirsiniz.
* Dil ve ayarlar tarayıcıda hatırlanır.

**Öğretmenler için: devreyi bağlantıyla paylaşmak.** **Dosya → Bağlantı
paylaş** komutu, devreyi içinde taşıyan bir bağlantıyı panoya kopyalar (masaüstü
sürümünde de çalışır). Bağlantıyı ödev mesajına veya ders sayfasına
yapıştırın; öğrenci tıkladığında tarayıcı sürümü aynı devreyle açılır.
Sunucuya hiçbir şey yüklenmez, devre bağlantının `#doc=` kısmındadır.
Hazır örnekler için kısa bağlantı da kullanılabilir, örneğin
`https://mehmetbilgin-bot.github.io/circuitcraft/#example=led_resistor`.
Masaüstü sürümünde **Dosya → Yol ya da bağlantı aç…** kutusuna böyle bir
bağlantı yapıştırılabilir.

![Tarayıcı sürümü](../screenshots/web-tr.png)

### Yol 2: Hazır paket indirme (Rust gerekmez)

<https://github.com/MehmetBilgin-bot/circuitcraft/releases> sayfasından
işletim sisteminize uygun `.zip` dosyasını indirin, açın ve `circuitcraft`
(Windows'ta `circuitcraft.exe`) dosyasına çift tıklayın.

| Sistem | Dosya |
|---|---|
| Windows 10/11 | `circuitcraft-windows-x86_64.zip` |
| macOS (Apple M işlemci) | `circuitcraft-macos-arm64.zip` |
| Linux | `circuitcraft-linux-x86_64.zip` |

* Windows "bilinmeyen yayıncı" uyarısı verebilir: **Ek bilgi → Yine de çalıştır**.
* macOS ilk açılışta engelleyebilir: dosyaya sağ tıklayıp **Aç**'ı seçin.
* Paketin içinde bu rehber (`BASLANGIC.md`) ve örnek betikler de vardır.

### Yol 3: Kaynak koddan derleme

1. Rust araç zincirini kurun: <https://rustup.rs> (Windows, macOS, Linux).
2. Proje klasöründe masaüstü uygulamasını başlatın:

   ```sh
   cargo run --release -p circuitcraft
   ```

İlk derleme birkaç dakika sürer; sonraki açılışlar hızlıdır.

## 2. Dili Türkçe yapmak

* Bilgisayarınızın dili Türkçe ise program kendiliğinden Türkçe açılır.
* Değilse **View → Language → Türkçe** (Türkçede **Görünüm → Dil**) menüsünü
  kullanın. Seçim bir sonraki açılışta da hatırlanır.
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
| **Menü çubuğu** (en üst) | **Dosya** (Yeni, Aç, Yol ya da bağlantı aç, Kaydet, Farklı kaydet, PDF olarak dışa aktar, Yazdır, Malzeme listesi, Bağlantı paylaş, Örnekler), **Düzen** (Geri al, Yinele, Döndür, Sil), **Görünüm** (sığdırma, tema, dil), **Yerleştir** (bütün parçalar, gruplar halinde), **Simülasyon**, **Yardım** |
| **Araç çubuğu** | Dosya ve düzenleme simgeleri, sık kullanılan parçalar, sığdırma düğmeleri ve simülasyon grubu: **Çalışma noktası** (Ⓥ), **Bitiş zamanı**, **UIC**, geçici durum (▶, F5), AC taraması ve **DC tarama…** (fareyle üzerine gelince adı görünür) |
| **Parça kütüphanesi** (sol üst) | Kategorilere ayrılmış, aranabilir parça listesi ve seçili parçanın sembol önizlemesi |
| **Proje** (sol alt) | Bileşenler, düğümler (net) ve kart bilgisi |
| **Şema / PCB / Osiloskop / Bode / DC tarama** sekmeleri | Devre çizimi, kart, zaman grafiği, frekans grafiği, DC tarama grafiği |
| **Özellikler** (sağ üst) | Seçili parçanın değeri, dalga biçimi ve parametreleri; parçayı ya da kabloyu silme |
| **Yapay Zekâ Ajanı / MCP** (sağ alt) | Dış yapay zekâ ajanlarının bağlantı durumu ve komut listesi |
| **Çıktı** (alt) | Çalışan komutlar, sonuçlar ve hata mesajları; en alttaki satır **komut konsolu**dur |
| **Durum çubuğu** (en alt) | Fare ipuçları, imlecin ızgara konumu ve sayfa bölgesi (ör. `B3`), ızgara aralığı, yakınlaştırma, seçili parça, MCP durumu |

**Çizim sayfası.** Şema, teknik resimdeki gibi bir kâğıt sayfanın üzerine
çizilir: kenarlarda bölge numaraları (1, 2, 3 …) ve harfleri (A, B, C …),
sağ alt köşede devrenin adını, sayfa boyutunu ve parça sayısını gösteren bir
**antet** (başlık bloğu) vardır. Sayfa A4 boyutundadır; parçalar sığmazsa
kendiliğinden A3, A2 … olur. Bütün sayfayı görmek için **Görünüm → Sayfayı
sığdır**, yalnızca devreye yakınlaşmak için **Parçaları sığdır** (Home) seçin.
Bir ızgara aralığı 2,54 mm'dir (0,1 inç).

![Çizim sayfası, bölgeler ve antet](../screenshots/desktop-tr-sheet.png)

**Tema.** **Görünüm → Tema** menüsünden **Açık (kâğıt sayfa)** ya da **Koyu
(grafit)** seçilebilir. Seçim hatırlanır. Dışa aktarılan resimler (komutla
alınan şema ve grafik görüntüleri) her zaman açık temadadır.

![Koyu tema](../screenshots/desktop-tr-dark.png)

Önemli fikir: programdaki **her işlem bir komuttur** (`schematic.add_component`,
`sim.run_tran` ...). Düğmeye basmak ile konsola komut yazmak aynı sonucu verir.

## 4. Alıştırma 1: RC alçak geçiren süzgeç (geçici durum)

Program açıldığında hazır örnek devre yüklüdür: 5 V basamak kaynağı **V1**,
**R1 = 1 kΩ** ve **C1 = 1 µF**.

1. Araç çubuğundaki **Bitiş zamanı** kutusuna tıklayıp `5m` yazın ve Enter'a
   basın (5 milisaniye; kutu `5 ms` gösterir). Kutu SI öneklerini anlar:
   `150n` = 150 ns, `2.5u` = 2,5 µs, `1` = 1 s.
2. ▶ düğmesine (**Geçici durum analizini çalıştır**) basın.
3. **Osiloskop** sekmesine geçin.

![Osiloskop](../screenshots/desktop-tr-scope.png)

**Ölçüm:** fareyi grafiğin üzerinde gezdirin; imlecin altındaki zaman ve
her sinyalin değeri bir kutuda gösterilir. İmleci 1 ms'ye getirip v(out)'u
okuyun.

![Osiloskopta imleçle ölçüm](../screenshots/desktop-tr-scope-cursor.png)

**Beklenen sonuç:** zaman sabiti τ = R·C = 1 ms. Kondansatör gerilimi

v(out)(t) = 5 · (1 − e^(−t/τ))

formülüyle yükselir; t = 1 ms anında yaklaşık **3,16 V** (son değerin %63'ü),
t = 5 ms anında ise yaklaşık **4,97 V** olur.

**Akımı görmek:** osiloskobun üstündeki **Göster** satırında **Akımlar**'ı
seçin. i(c1) kondansatörün, i(r1) direncin akımıdır; seri bağlı oldukları
için iki eğri üst üste çakışır. Akım ilk anda 5 V / 1 kΩ = **5 mA** ile
başlar ve i(t) = 5 mA · e^(−t/τ) formülüyle azalır: t = 1 ms'de yaklaşık
**1,84 mA**. i(v1) aynı büyüklüktedir ama işareti eksidir, çünkü kaynak
devreye güç verir (SPICE kuralı).

![Osiloskopta akımlar](../screenshots/desktop-tr-scope-currents.png)

**Soru:** R1'i 2 kΩ yaparsanız 1 ms anındaki gerilim ne olur? Şemada R1'e
tıklayın, sağdaki **Özellikler** panelinde **Değer** kutusuna `2k` yazıp
Enter'a basın ve simülasyonu tekrarlayın. Aynı işi konsoldan da yapabilirsiniz:

```
schematic.set_value {"ref": "R1", "value": "2k"}
```

## 5. Alıştırma 2: Frekans cevabı (AC analizi, Bode)

Aynı devrede araç çubuğunda ▶'nin yanındaki düğmeye (**AC taraması 1 Hz – 1 MHz**)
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
Bode grafiğinde de fareyle değer okunabilir: genliğin −3 dB olduğu frekansı
bulun ve 159 Hz ile karşılaştırın.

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

## 7. Hazır örnekler ve DC tarama

**Dosya → Örnekler** menüsü hazır devreleri açar ve her birinin
asıl simülasyonunu hemen çalıştırır. Örnekler konulara ayrılmıştır
(Temel devreler; Diyotlar ve LED'ler; Transistörler; Op-amp ve
davranışsal kaynaklar; Anahtarlar, röleler ve canlı simülasyon;
Mikrodenetleyiciler). Bu
kılavuzda **Dosya → Örnekler → …** yazan yerlerde önce konuyu, sonra
örneği seçin.

![Konulara ayrılmış Örnekler menüsü](../screenshots/desktop-tr-examples-menu.png)

| Örnek | Açılınca çalışan analiz | Bakılacak yer |
|---|---|---|
| RC alçak geçiren süzgeç | Geçici durum, 5 ms | Osiloskop |
| Dolu kondansatörün boşalması | Geçici durum (UIC), 5 ms | Osiloskop |
| Gerilim bölücü | Çalışma noktası | Şema (mavi kutucuklar) |
| Yarım dalga doğrultucu | Geçici durum, 40 ms | Osiloskop |
| Seri RLC salınımı | Geçici durum, 1 ms | Osiloskop |
| Diyot akım-gerilim eğrisi | DC tarama, −2 V … 5 V | DC tarama sekmesi |
| Diyot termometre | Sıcaklık taraması, −40 °C … 125 °C | DC tarama sekmesi |
| Diyodun ters toparlanması | Geçici durum, 150 ns | Osiloskop (Akımlar) |
| Zener regülatör | DC tarama, 0 V … 20 V | DC tarama sekmesi |
| Seri dirençli LED | Çalışma noktası | Şema (mavi kutucuklar) |
| Ortak emetörlü yükselteç | Geçici durum, 3 ms | Osiloskop |
| Geçiş distorsiyonu: B ve AB sınıfı çıkış katı | Distorsiyon analizi, 9 harmonik | Distorsiyon sekmesi, Alıştırma 41 |
| CMOS evirici | DC tarama, 0 V … 5 V | DC tarama sekmesi |
| Eviren op-amp yükselteç | Geçici durum, 2 ms | Osiloskop |
| Op-amp bant genişliği | AC tarama, 10 Hz … 10 MHz | Bode sekmesi |
| Gerçek op-amp: yükselme hızı ve çıkış sınırı (LM741) | Geçici durum, 200 µs | Osiloskop, Alıştırma 28 |
| Ön yükselteç gürültüsü (NE5532) | Gürültü analizi, 1 Hz … 1 MHz | Gürültü sekmesi, Alıştırma 30 |
| Toleranslar: Sallen-Key süzgeci | Monte Carlo, 500 devre | Monte Carlo sekmesi, Alıştırma 29 |
| Ölçümler: veri sayfasına göre sınanan süzgeç | Ölçüm betiği: geçici durum ve AC | Ölçümler sekmesi, Alıştırma 42 |
| Sayfalar: iki kez kullanılan süzgeç katı | AC tarama, 10 Hz … 100 kHz | Bode ve Şema, Alıştırma 32 |
| Sayfalar: tek bant geçiren süzgeç, üç ayrı frekans | AC tarama, 10 Hz … 100 kHz | Bode ve Şema, Alıştırma 35 |
| Parametreli RC alçak geçiren bloklar | AC tarama, 10 Hz … 1 MHz | Bode sekmesi |
| AM modülatörü | Geçici durum, 2 ms | Osiloskop |
| Yumuşak sınırlayıcı | Geçici durum, 3 ms | Osiloskop |
| Gövde etkisi (4 uçlu MOSFET) | DC tarama, 0 V … 5 V | DC tarama sekmesi |
| Kısa kanal: seviye 1 ve seviye 3 MOSFET | DC tarama, 0 V … 5 V | DC tarama sekmesi (Akımlar) |
| BSIM3 model kartı: aynı W/L, iki farklı boy | DC tarama, 0 V … 3,3 V | DC tarama sekmesi (Akımlar), Alıştırma 31 |
| BSIM4 model kartı: 60 nm transistörün kaçak akımı | DC tarama, 0 V … 1,2 V | DC tarama sekmesi (Akımlar), Alıştırma 33 |
| Ayrık ±12 V besleme (güç sembolleri ve net etiketleri) | Çalışma noktası | Şema (mavi kutucuklar), bölüm 8 |
| Röle ve iki lamba (sigorta, ani akım) | Geçici durum, 200 ms | Osiloskop (Akımlar), Alıştırma 20 |
| Canlı panel (anahtarlar, buton, röle, lamba, motor) | Çalışma noktası; sonra canlı simülasyon (F6) | Şema, Alıştırma 21 |
| Arduino Uno (yanıp sönen LED, buton, analog giriş, PWM) | Geçici durum, 10 ms; sonra canlı simülasyon (F6) | Osiloskop ve Şema, Alıştırma 27 |
| Veri yolu: Arduino Uno portunda 8 bit merdiven DAC | Geçici durum, 5 ms | Osiloskop ve Şema, Alıştırma 34 |
| Blue Pill (STM32F103: LED, buton, potansiyometre, seri port, 12 bit PWM) | Geçici durum, 20 ms; sonra canlı simülasyon (F6) | Osiloskop ve Şema, Alıştırma 40 |

Bu devrelerin sonuçları her sürümde ngspice ile karşılaştırılarak test edilir
(fark tepe değerin %0,2'sinden küçük).

Grafiklerin üstündeki sinyal adlarına (`v(out)`, `i(d1)` …) tıklayarak bir
sinyali gizleyebilir ya da yeniden gösterebilirsiniz.

### Alıştırma 4: Diyotun akım-gerilim eğrisi

**Dosya → Örnekler → Diyot akım-gerilim eğrisi** seçin. **DC tarama** sekmesinde
**Akımlar** seçiliyken diyot akımı `i(d1)` görünür; seri bağlı olduğu için
`i(r1)` aynı eğrinin üstündedir.

![Diyot I-V eğrisi](../screenshots/desktop-tr-diode-iv.png)

**Beklenen sonuç** (R1 = 100 Ω, IS = 10 fA, N = 1,05):

| V1 | Diyot gerilimi v(a) | Diyot akımı i(d1) |
|---|---|---|
| 1 V | 0,716 V | 2,84 mA |
| 2 V | 0,756 V | 12,4 mA |
| 5 V | 0,789 V | 42,1 mA |

**Sorular:**

1. **Gerilimler**'e geçin ve v(a)'nın V1 büyüdükçe neden neredeyse sabit
   kaldığını açıklayın.
2. V1 negatifken akım neden neredeyse sıfırdır?
3. **DC tarama…** düğmesiyle taramayı 0–1 V aralığında, 0,01 V adımla tekrar
   edin ve diyotun "iletime geçtiği" gerilimi bulun.

### Alıştırma 5: LED ve ön direnç

**Dosya → Örnekler → Seri dirençli LED** devresini açın: 5 V kaynak, **R1 = 330 Ω**
ve kırmızı bir **LED1**. Çalışma noktası kendiliğinden hesaplanır; akım
geçen LED şemada kırmızı parlar (akım arttıkça daha parlak).

![Parlayan LED](../screenshots/desktop-tr-led.png)

**Beklenen sonuç:** LED üzerindeki gerilim a ≈ **1,90 V**. Dirençteki
gerilim 5 − 1,90 = 3,10 V olduğundan akım I = 3,10 V / 330 Ω ≈ **9,4 mA**.

1. LED akımını yaklaşık 20 mA yapmak için R1 kaç ohm olmalı? Hesaplayın,
   değeri girin ve **Çalışma noktası** ile kontrol edin.
2. R1 = 10 kΩ yapın. LED neden artık parlamıyor? (Akımı hesaplayın.)
3. Parça kütüphanesinden (**Yarı iletkenler → LED**) kendi devrenizi kurun. LED'i ters
   bağlarsanız ne olur?

Not: LED modeli genel bir kırmızı LED'dir (IS = 1e-18 A, N = 2); belirli
bir ürünün değerleri değildir. Özellikler panelinden değiştirilebilir.

### Alıştırma 6: Eviren op-amp yükselteç

**Dosya → Örnekler → Eviren op-amp yükselteç** devresini açın: 0,5 V tepe değerli,
1 kHz sinüs giriş, **R1 = 10 kΩ**, geri besleme direnci **R2 = 47 kΩ**,
op-amp **U1** ve yük **RL = 2 kΩ**.

![Op-amp osiloskopu](../screenshots/desktop-tr-opamp-scope.png)

**Beklenen sonuç:** kazanç −R2/R1 = **−4,7**. Çıkış girişin ters işaretlisidir
ve tepe değeri 0,5 · 4,7 ≈ **2,35 V** olur. Eviren girişteki gerilim v(inv)
neredeyse sıfırdır (birkaç µV). Buna "sanal toprak" denir.

1. R2'yi 100 kΩ yapın; yeni kazancı hesaplayıp ölçün.
2. U1'i seçin ve **Açık çevrim kazancı** değerini 1e5'ten 100'e düşürün.
   Kazanç neden artık tam −4,7 değil?

Bu op-amp modeli sonlu kazançlı ideal bir yükselteçtir: besleme sınırı,
bant genişliği ve yükselme hızı (slew rate) yoktur. Bunları içeren
**Gerçek op-amp** parçası Alıştırma 28'dedir. Parça kütüphanesinin
**Bağımlı kaynaklar** grubunda gerilim kontrollü gerilim kaynağı (E) ve akım
kaynağı (G) da bulunur.

### Alıştırma 7: Dolu kondansatörün boşalması (başlangıç koşulu)

**Dosya → Örnekler → Dolu kondansatörün boşalması** devresini açın: **C1 = 1 µF**,
**R1 = 1 kΩ** ve hiç kaynak yok. C1 seçiliyken Özellikler panelinde
**Başlangıç gerilimi (V, UIC) = 5** yazar. Araç çubuğunda **UIC**
kutusu işaretlidir.

Normalde geçici analiz önce çalışma noktasını (DC çözümü) bulur. Bu devrede
kaynak olmadığı için çalışma noktasında her yer 0 V'tur. **UIC** (use initial
conditions, başlangıç koşullarını kullan) işaretliyken çalışma noktası
atlanır; kondansatör 5 V ile, bobinler de **Başlangıç akımı (A, UIC)**
değeriyle başlar.

![Kondansatörün boşalması](../screenshots/desktop-tr-uic-discharge.png)

**Beklenen sonuç:** v(out) = 5 · e^(−t/τ), zaman sabiti τ = R·C = **1 ms**.

| t | v(out) |
|---|---|
| 0 | 5,000 V |
| 1 ms | 1,839 V |
| 2 ms | 0,677 V |
| 5 ms | 0,034 V |

**Sorular:**

1. **UIC** kutusunu kaldırıp ▶ ile yeniden çalıştırın. Neden düz bir 0 V
   çizgisi görürsünüz?
2. R1'i 2 kΩ yapın. Yeni τ değerini hesaplayın ve gerilimin 1,84 V'a indiği
   anı imleçle ölçün.
3. Kütüphaneden bir bobin (10 mH) ve ona paralel bir direnç (10 Ω) kurun.
   Bobinin başlangıç akımını 0,1 A yapın ve **UIC** ile çalıştırın. Akım
   hangi zaman sabitiyle sönümlenir? (τ = L/R)

Konsoldan aynı işler:

```
schematic.set_value {"ref": "C1", "params": {"ic": 5}}
sim.run_tran {"tstop": 0.005, "uic": true}
```

Düğüm gerilimleri için SPICE'taki `.ic` karşılığı `ic` parametresidir:
`sim.run_tran {"tstop": 0.005, "ic": {"out": 2}}`. UIC olmadan bu değerler
çalışma noktası hesaplanırken düğümü sabit tutar ve t = 0'da serbest bırakır.
UIC ile ise kendi başlangıç gerilimi verilmemiş kondansatörlere uygulanır.

### Alıştırma 8: Sıcaklığın etkisi (diyot termometre)

**Dosya → Örnekler → Diyot termometre** devresini açın. Solda 1 mA'lik akım
kaynağı **I1** bir diyotu (**D1**) iletimde tutar. Sağda 5 V'luk kaynak iki
1 kΩ'luk direnci besler; üstteki **R1**'in sıcaklık katsayısı
**TC1 = 0,0039 1/°C**'dir (bakır tel gibi). Örnek açılınca sıcaklık
−40 °C'den 125 °C'ye 5'er derece taranır ve **DC tarama** sekmesinde
gerilimler sıcaklığa göre çizilir.

![Sıcaklık taraması](../screenshots/desktop-tr-temp-sweep.png)

**Beklenen sonuç:**

| Sıcaklık | v(a), diyot | v(b), bölücü |
|---|---|---|
| −40 °C | 0,797 V | 2,876 V |
| 0 °C | 0,733 V | 2,639 V |
| 27 °C | 0,688 V | 2,500 V |
| 85 °C | 0,590 V | 2,246 V |
| 125 °C | 0,521 V | 2,099 V |

Diyot gerilimi her derecede yaklaşık 1,7 mV düşer; bu yüzden diyotlar basit
sıcaklık algılayıcısı olarak kullanılır. R1 ısındıkça büyür,
R1 = 1 kΩ · (1 + 0,0039 · (T − 27 °C)), bu yüzden v(b) düşer.

**Sıcaklık ayarı.** Araç çubuğundaki **Sıcaklık (°C)** kutusu bütün
analizlerin (çalışma noktası, geçici durum, AC, DC tarama) yapıldığı
sıcaklıktır; varsayılan değer SPICE'taki gibi 27 °C'dir. Parça değerleri
27 °C için yazılır. Bir direnç seçiliyken Özellikler panelinde **TC1** ve
**TC2**, bir diyot seçiliyken **XTI** ve **EG** alanları vardır. DC tarama
penceresinde taranan kaynak olarak **Sıcaklık (°C)** seçilebilir.

**Sorular:**

1. Araç çubuğunda sıcaklığı 100 yapın ve Ⓥ (çalışma noktası) ile çalıştırın.
   Diyot gerilimi kaç volt olur? 27 °C'deki 0,688 V'tan ne kadar düştü?
2. R1'in TC1 değerini 0 yapın ve taramayı yeniden çalıştırın (DC tarama
   penceresi, kaynak: Sıcaklık). v(b) neden artık düz bir çizgi?
3. D1'in **EG** değerini 0,69 ve **XTI** değerini 2 yapın (Schottky diyotuna
   benzer). Eğim nasıl değişti? İpucu: eğim yaklaşık (V − EG − XTI·Vt) / T'dir.

Konsoldan aynı işler:

```
sim.run_op {"temp": 100}
schematic.set_value {"ref": "R1", "params": {"tc1": 0.0039, "tc2": 0}}
sim.run_dc {"source": "temp", "start": -40, "stop": 125, "step": 5}
```

SPICE dosyalarındaki `.temp 85`, `.options tnom=25`, `R1 a b 1k tc1=3.9m`,
`.model dm D(IS=1e-14 XTI=3 EG=1.11)` ve `.dc temp -40 125 5` satırları da
okunur. Parametreleri başka bir sıcaklıkta (TNOM) verilmiş bir dosya içe
aktarılırken değerler 27 °C'ye çevrilir; devrenin davranışı değişmez.

### Alıştırma 9: Diyodun ters toparlanması (depolanan yük)

Gerçek bir diyot iletimdeyken jonksiyonda yük depolar. Gerilim aniden ters
çevrildiğinde bu yük boşalana kadar diyot bir süre **ters yönde** de akım
geçirir; buna **ters toparlanma** denir. Hızlı anahtarlamalı devrelerde
(anahtarlamalı güç kaynakları, motor sürücüleri) kayıpların ve gürültünün
önemli bir kaynağıdır.

**Dosya → Örnekler → Diyodun ters toparlanması** devresini açın. Kare dalga
kaynağı **V1**, 20 ns'de +5 V'tan −5 V'a iner; **R1 = 100 Ω** üzerinden
**D1** diyotunu sürer. D1'in Özellikler panelinde yeni parametreler var:

![Diyot parametreleri](../screenshots/desktop-tr-diode-params.png)

| Parametre | Anlamı | Örnekteki değer |
|---|---|---|
| **RS** | Seri direnç (gövde ve bağlantı direnci) | 1 Ω |
| **CJO** | Sıfır gerilimdeki jonksiyon kapasitesi | 5 pF |
| **VJ**, **M** | Jonksiyon potansiyeli ve derecelenme katsayısı: ters gerilim arttıkça kapasite CJO / (1 + V/VJ)^M olarak azalır | 0,75 V; 0,4 |
| **FC** | İleri yönde kapasite formülünün doğrusallaştırıldığı nokta (FC·VJ) | 0,5 |
| **TT** | Geçiş süresi: depolanan yük Q = TT · I | 100 ns |

Örnek açılınca geçici durum analizi çalışır. **Osiloskop** sekmesinde
**Akımlar**'ı seçin:

![Ters toparlanma](../screenshots/desktop-tr-recovery.png)

**Beklenen sonuç:** İletimde yaklaşık **+42 mA** akar. Kaynak −5 V'a inince
akım hemen sıfırlanmaz: yaklaşık **−57 mA** ters akım yaklaşık **56 ns**
sürer, sonra diyot birden kesime geçer ve v(a) −5 V'a iner. Bu süre
yaklaşık ts ≈ TT · ln(1 + I_ileri / I_ters) = 100 ns · ln(1 + 42/57) ≈ 55 ns
formülüyle bulunur. (Görüntüdeki gibi her iki geçişi görmek için **Bitiş
zamanı**'nı `300n` yapıp F5'e basın.)

**Sorular:**

1. D1'in **TT** değerini `10n` yapın ve F5'e basın. Ters akım ne kadar sürdü?
   TT = 0 olunca ne olur? (Hızlı ve Schottky diyotların TT'si çok küçüktür.)
2. R1'i `1k` yapın. Akımlar kaç kat küçüldü? Toparlanma süresi neden
   neredeyse aynı kaldı? İpucu: formüldeki akım oranına bakın.
3. TT'yi 0 yapıp **CJO**'yu `100p` yapın. Kesime geçiş neden artık ani değil
   de RC eğrisi gibi yuvarlak?

Konsoldan aynı işler:

```
document.load_example {"name": "diode_recovery"}
schematic.set_value {"ref": "D1", "params": {"tt": 1e-8}}
sim.run_tran {"tstop": 3e-7}
```

SPICE dosyalarında `.model dsw D(IS=1e-14 RS=1 CJO=5p VJ=0.75 M=0.4 TT=100n)`
satırı okunur (`CJ0`, `PB`, `MJ` yazımları da kabul edilir). Sonuçlar
ngspice ile karşılaştırılarak test edilir. Seri direnç simülatörde ayrı bir
iç düğümle (`d1:a`) çözülür; bu düğüm sonuçlarda gösterilmez.

### Alıştırma 10: Zener diyotla gerilim regülatörü

Zener diyot ters yönde, **kırılma gerilimi** (BV) denen bir değere kadar
neredeyse hiç akım geçirmez; bu gerilime ulaşınca akım hızla artar ve
diyotun gerilimi BV'nin hemen üstünde kalır. Bu yüzden en basit gerilim
regülatörü bir seri direnç ile bir zener diyottur.

**Dosya → Örnekler → Zener regülatör** devresini açın. Giriş **V1**,
**R1 = 220 Ω** üzerinden çıkışı besler; çıkışta 5,1 V'luk zener **D1**
(katodu yukarıda, anodu toprakta) ve **R2 = 1 kΩ** yük vardır. Zener diyot
parça kütüphanesinde **Yarı iletkenler** altında **Zener diyot (5,1 V)**
olarak bulunur; sembolündeki katot çizgisinin uçları kıvrıktır.

![Zener regülatör](../screenshots/desktop-tr-zener.png)

Örnek açılınca V1 0'dan 20 V'a taranır ve **DC tarama** sekmesinde giriş
ve çıkış gerilimleri çizilir:

![Zener taraması](../screenshots/desktop-tr-zener-sweep.png)

**Beklenen sonuç:**

| V1 | v(out) | Zener akımı |
|---|---|---|
| 4 V | 3,28 V | ≈ 0 |
| 6 V | 4,92 V | ≈ 0 |
| 8 V | 5,15 V | 7,8 mA |
| 12 V | 5,18 V | 25,8 mA |
| 20 V | 5,21 V | 62,0 mA |

Girişte yaklaşık 6,2 V'a kadar devre basit bir gerilim bölücüdür
(v(out) = V1 · 1000 / 1220). Zener kırılmaya girince giriş 8 V'tan 20 V'a
çıksa da çıkış yalnızca 54 mV değişir. Fazla akım zener üzerinden toprağa
akar. **Akımlar** görünümünde i(d1) negatiftir, çünkü akım katottan anoda
(ters yönde) akar.

Zener diyot seçiliyken Özellikler panelinde **Zener gerilimi BV** ve
**Kırılma akımı IBV** alanları vardır: diyot −BV geriliminde IBV kadar ters
akım geçirir (varsayılan 5,1 V'ta 1 mA). Sıradan diyot ve LED'lerde de
**BV** verilebilir (0 = kırılma yok).

**Sorular:**

1. V1 = 20 V iken zenerde ne kadar güç harcanır (P = V · I)? 0,5 W'lık bir
   zener yeterli mi?
2. Taramayı V1 = 12 V'ta düşünün. R2'yi `100` yapın ve Ⓥ ile çalıştırın.
   Çıkış neden 3,75 V'a düştü? İpucu: R1 üzerinden en fazla ne kadar akım
   gelebilir, 5,1 V'ta 100 Ω'luk yük ne kadar ister?
3. D1'in **BV** değerini `3.3` yapın ve taramayı yeniden çalıştırın.
   Regülasyon hangi giriş geriliminde başlıyor?

Konsoldan aynı işler:

```
document.load_example {"name": "zener_regulator"}
schematic.set_value {"ref": "R2", "value": "100"}
sim.run_op {}
```

SPICE dosyalarındaki `.model dz D(IS=1e-14 BV=5.1 IBV=1m)` satırı okunur;
BV'si olan diyotlar şemaya zener sembolüyle aktarılır.

### Alıştırma 11: Ortak emetörlü transistör yükselteç

Bipolar transistörde (BJT) küçük bir **baz akımı**, ondan yaklaşık
**β (beta)** kat büyük bir **kolektör akımını** kontrol eder. Ortak
emetörlü (OE) bağlantı en çok kullanılan yükselteç devresidir: giriş baza,
çıkış kolektörden alınır.

**Dosya → Örnekler → Ortak emetörlü yükselteç** devresini açın. NPN
transistör **Q1**, **R1 = 47 kΩ** ve **R2 = 10 kΩ** gerilim bölücüsüyle
kutuplanır; kolektörde **RC = 4,7 kΩ**, emetörde **RE = 1 kΩ** vardır ve
devre **V2 = 12 V** ile beslenir. **V1** (0,2 V tepe, 1 kHz sinüs) baza
**C1 = 10 µF** kuplaj kondansatörü üzerinden bağlanır. NPN ve PNP
transistörler parça kütüphanesinde **Yarı iletkenler** altındadır.
Pinleri **C** (kolektör), **B** (baz) ve **E** (emetör) diye adlandırılır;
emetördeki ok NPN'de dışarı, PNP'de içeri bakar.

![Ortak emetörlü yükselteç](../screenshots/desktop-tr-bjt.png)

Transistör seçiliyken Özellikler panelinde en çok kullanılan model
parametreleri (IS, BF, VAF, …) görünür; **Tüm model parametrelerini
göster** kutusu Gummel-Poon modelinin 28 parametresinin hepsini açar.
VAF, VAR, IKF ve IKR için 0 "sonsuz" demektir (SPICE'taki gibi).

Örnek açılınca 3 ms'lik geçici durum analizi çalışır:

![Yükselteç osiloskopu](../screenshots/desktop-tr-bjt-scope.png)

**Beklenen sonuç (çalışma noktası, Ⓥ):**

| Büyüklük | Simülasyon | Elle yaklaşık hesap |
|---|---|---|
| v(b) | 2,05 V | 12 · 10k / 57k ≈ 2,1 V |
| v(e) | 1,38 V | v(b) − 0,65 V ≈ 1,45 V |
| ic(q1) | 1,38 mA | v(e) / RE ≈ 1,45 mA |
| ib(q1) | 7,0 µA | ic / β |
| v(c) | 5,53 V | 12 − 4,7k · ic ≈ 5,2 V |

Elle hesap bölücüden akan baz akımını ve 0,66 V'luk gerçek V<sub>BE</sub>'yi
ihmal ettiği için biraz farklıdır. Simülasyonda β = ic / ib ≈ 197'dir
(modeldeki BF = 200; kaçak akım ve Early etkisi küçük bir fark yaratır).

Osiloskopta girişin 0,4 V tepeden tepeye salınımı kolektörde **1,83 V**
olur ve **ters döner**: kazanç yaklaşık **−4,6**. Emetör direnci olan bir
OE katında kazanç yaklaşık **−RC / RE = −4,7**'dir; aradaki fark
transistörün kendi iç emetör direncinden (r<sub>e</sub> ≈ 26 mV / I<sub>E</sub>
≈ 19 Ω) gelir. Akımlar görünümünde **ic(q1)**, **ib(q1)** ve **ie(q1)**
uç akımları vardır (uca giren akım pozitif; ie = −(ic + ib)).

**Sorular:**

1. Tablodaki elle hesabı siz de yapın. v(c) için hangi varsayım en büyük
   farkı yaratıyor?
2. V1'in genliğini `1` V yapın ve geçici durumu yeniden çalıştırın. Çıkışın
   üst yarısı hâlâ yaklaşık 4,6 V salınırken alt yarısı neden 2,2 V
   civarında kırpılıyor? İpucu: v(c) ile v(e)'yi aynı anda izleyin;
   transistör **doyuma** girer.
3. Q1'in **BF** değerini `100` yapın (β yarıya iner) ve Ⓥ ile çalıştırın.
   v(c) yalnızca 5,53 V'tan 5,79 V'a çıkar. Emetör direnci kutuplamayı
   β'dan neden bu kadar bağımsız kılıyor?

Konsoldan aynı işler:

```
document.load_example {"name": "ce_amplifier"}
schematic.set_value {"ref": "Q1", "params": {"bf": 100}}
sim.run_op {}
```

SPICE dosyalarındaki `Q1 c b e qn` kartı ve
`.model qn NPN(IS=1e-14 BF=200 VAF=100)` satırı okunur; transistörler
şemaya NPN / PNP sembolüyle aktarılır.

### Alıştırma 12: CMOS evirici (MOSFET)

MOSFET'te kapıya (G) uygulanan gerilim, akaç (D) ile kaynak (S) arasındaki
kanalı açar ya da kapatır; kapıdan neredeyse hiç akım akmaz. Bir **NMOS**
ile bir **PMOS** transistör üst üste bağlanınca bütün sayısal entegrelerin
temel taşı olan **CMOS evirici** (NOT kapısı) elde edilir.

**Dosya → Örnekler → CMOS evirici** devresini açın. Üstteki **MP**
(PMOS) kaynağıyla **V2 = 5 V** beslemeye, alttaki **MN** (NMOS) kaynağıyla
toprağa bağlıdır. İki kapı birleşip **in** girişini, iki akaç birleşip
**out** çıkışını oluşturur. NMOS ve PMOS transistörler parça kütüphanesinde
**Yarı iletkenler** altındadır. Pinleri **D** (akaç), **G** (kapı) ve **S**
(kaynak) diye adlandırılır. Gövde (bulk) ucu, ayrık transistörlerde olduğu
gibi kaynağa bağlıdır. Oku NMOS'ta kanala doğru, PMOS'ta kanaldan dışarı
bakar.

![CMOS evirici](../screenshots/desktop-tr-cmos.png)

Transistör seçiliyken Özellikler panelinde eşik gerilimi **VTO**, **KP**,
**LAMBDA**, **GAMMA**, oksit kalınlığı **TOX** ile kanal genişliği **W** ve
uzunluğu **L** görünür. Varsayılan NMOS W = 10 µm, PMOS W = 25 µm'dir
(L = 1 µm). PMOS daha geniştir, çünkü boşlukların hareketliliği
elektronlarınkinden düşüktür (KP 40 µA/V² ile 100 µA/V²).

Örnek açılınca giriş V1 0'dan 5 V'a taranır:

![CMOS evirici taraması](../screenshots/desktop-tr-cmos-sweep.png)

**Beklenen sonuç:**

| Giriş | Çıkış | MN akımı id(mn) |
|---|---|---|
| 0 V | 5,00 V | ≈ 0 |
| 1,5 V | 4,90 V | 0,27 mA |
| 2,52 V (eşik) | 2,52 V | ≈ 1,5 mA |
| 3,5 V | 0,11 V | 0,29 mA |
| 5 V | 0,00 V | ≈ 0 |

Çıkışın girişe eşit olduğu **anahtarlama eşiği** V<sub>M</sub> ≈ **2,52 V**,
yani beslemenin neredeyse tam yarısıdır. Nedeni iki transistörün
β = KP · W / L değerlerinin eşit olmasıdır (100 µ · 10 = 40 µ · 25 =
1 mA/V²). **Akımlar** görünümünde id(mn) yalnızca geçiş sırasında akar.
Tepe değeri yaklaşık **1,56 mA**'dir (giriş ≈ 2,54 V). Girişin 0 V ya da
5 V olduğu durumlarda transistörlerden biri tamamen kapalıdır ve devre
neredeyse hiç güç harcamaz.

**Sorular:**

1. NMOS doymadayken I<sub>D</sub> = β/2 · (V<sub>GS</sub> − V<sub>TO</sub>)²
   (λ ihmal) formülünü kullanarak V<sub>M</sub>'yi elle bulun. İpucu:
   eşikte iki transistörün akımı eşittir.
2. MP'nin **W** değerini `10u` yapın ve taramayı yeniden çalıştırın. Eşik
   neden **2,14 V**'a iner?
3. CMOS kapıların, girişleri sabitken neredeyse hiç akım çekmemesi
   sayısal devreler için neden önemlidir?

Konsoldan aynı işler:

```
document.load_example {"name": "cmos_inverter"}
schematic.set_value {"ref": "MP", "params": {"w": 10e-6}}
sim.run_dc {"source": "V1", "start": 0, "stop": 5, "step": 0.01}
```

SPICE dosyalarındaki `M1 d g s b nm L=1u W=10u` kartı ve
`.model nm NMOS(LEVEL=1 VTO=0.8 KP=100u)` satırı okunur. Gövdesi kaynağa
bağlı olan MOSFET'ler şemaya NMOS / PMOS sembolüyle aktarılır.

### Alıştırma 13: Op-amp bant genişliği (alt devre)

Gerçek bir op-amp'ın kazancı frekans arttıkça düşer. Üreticiler bu
davranışı **makro model** denen küçük bir SPICE devresiyle verir:
`.subckt` ile `.ends` arasına yazılmış dirençler, kondansatörler ve
kontrollü kaynaklar. CircuitCraft böyle bir **alt devreyi** (subcircuit)
şemada tek bir **blok** olarak kullanır. Bloğun pinleri, alt devrenin
`.subckt` satırındaki portlardır.

**Dosya → Örnekler → Op-amp bant genişliği** devresini açın. **X1** bloğu
`opamp1` adlı makro modeli kullanır (pinler **inp**, **inn**, **out**).
R2 = 10 kΩ ve R1 = 1 kΩ ile kurulmuş bir evirmeyen yükselteçtir, kazancı
1 + R2/R1 = 11'dir. Örnek açılınca 10 Hz ile 10 MHz arasında AC tarama
çalışır ve **Bode** sekmesi açılır.

![Alt devre bloğu ve özellikleri](../screenshots/desktop-tr-subckt.png)

X1 seçiliyken Özellikler panelinde **Model** listesi, **Pinler** ve
**Modeli düzenle…** düğmesi görünür. Model listesinde yalnızca aynı pinlere
sahip modeller vardır, böylece bir op-amp modelini kabloları bozmadan
başkasıyla değiştirebilirsiniz. **Modeli düzenle…** modelin metnini açar:

![Alt devre modeli penceresi](../screenshots/desktop-tr-subckt-model.png)

Modelde **Rin** 1 MΩ giriş direncidir. **G1** girişler arasındaki farkı
1 mS geçiş iletkenliğiyle akıma çevirir. Bu akım **R1** = 100 MΩ ile
**C1** = 159,155 pF'a akar. DC kazanç gm · R1 = 10⁵ (100 dB), kutup
1 / (2π · R1 · C1) = 10 Hz'dir. **E1** birim kazançlı bir tampondur,
**Rout** = 75 Ω çıkış direncidir. Kazanç-bant genişliği çarpımı
10⁵ · 10 Hz = **1 MHz**'dir.

![Op-amp bant genişliği, Bode diyagramı](../screenshots/desktop-tr-subckt-bode.png)

**Beklenen sonuç:**

| Büyüklük | Değer |
|---|---|
| Alçak frekans kazancı | 20,83 dB (11 kat) |
| −3 dB frekansı | ≈ 89,5 kHz (≈ 1 MHz / 11) |
| Faz, 100 kHz'de | −48,2° |
| Kazanç, 1 MHz'de | −0,17 dB (yaklaşık 1 kat) |

Kapalı çevrim bant genişliği yaklaşık **kazanç-bant genişliği çarpımı /
kazanç** kadardır: 1 MHz / 11 ≈ 91 kHz. Çıkış direnci Rout ile yük
nedeniyle sonuç biraz daha düşüktür (89,5 kHz). Faz, −3 dB frekansı
yakınında −45° civarındadır. Blok içindeki düğümler blok adıyla
adlandırılır: sonuçlardaki `v(x1.n1)`, X1 içindeki n1 düğümüdür.

**Sorular:**

1. Kazancı 1 + R2/R1 formülüyle elle hesaplayıp dB'ye çevirin
   (20 · log₁₀ 11).
2. R2'yi `100k` yapın ve AC taramayı yeniden çalıştırın. Kazanç
   **40,08 dB**'ye (101 kat) çıkar, −3 dB frekansı **≈ 9,8 kHz**'e iner.
   Kazanç ile bant genişliğinin çarpımı neden yaklaşık 1 MHz'de kalır?
3. Model metnindeki G1 ve C1 değerlerinden kazanç-bant genişliği
   çarpımını bulun: GBW = gm / (2π · C1). R1 neden sonucu etkilemez?

Konsoldan aynı işler:

```
document.load_example {"name": "opamp_bandwidth"}
schematic.set_value {"ref": "R2", "value": "100k"}
sim.run_ac {"sweep": "dec", "points": 20, "fstart": 10, "fstop": 1e7}
```

#### Kendi SPICE modelinizi eklemek

1. **Yerleştir → SPICE modeli ekle…** menüsünü (ya da parça kütüphanesinde
   **Alt devreler (SPICE modelleri)** başlığının altındaki **SPICE modeli
   ekle…** düğmesini) seçin.
2. Üreticinin `.subckt … .ends` metnini, kullandığı `.model` kartları ve
   iç alt devreleriyle birlikte yapıştırın. Metinde birden çok tanım
   varsa, başka tanımlarca kullanılmayan tanım kendiliğinden seçilir.
   Böyle birden çok tanım varsa kullanılacak olanın adını **Kullanılacak
   alt devre** kutusuna yazın.
3. **Tanımla** düğmesine basın. Model belgeye kaydedilir, parça
   kütüphanesinde **Alt devreler** altında görünür ve blok yerleştirmeye
   hazır olur. Pinler `.subckt` satırındaki sırayla dizilir: ilk yarısı
   bloğun soluna, kalanı sağına.

Bağlanmamış bir blok pini açık uç olarak kalır ve kendi düğümü olur
(örneğin `x2.b`). Model metinleri sizin belgenizde saklanır, CircuitCraft
üretici modellerini kendisi dağıtmaz. SPICE dosyası açılırken `X`
kartları blok olur. SPICE olarak kaydederken her blok bir `X` kartı olarak,
model metni de bir kez yazılır.

```
schematic.define_subcircuit {"text": ".subckt tee a b c\nR1 a b 1k\nR2 b c 2k\n.ends"}
schematic.add_component {"kind": "subcircuit", "value": "tee", "x": 20, "y": 10}
schematic.list_subcircuits {}
```

### Alıştırma 14: Parametreli alt devre (PARAMS:)

Üretici modellerinin çoğu sabit değerler yerine **parametreler** kullanır:
`.param` satırları, `.subckt` satırındaki `PARAMS:` listesi ve süslü
parantez içindeki **ifadeler** (`{1/(2*pi*fc*r)}`). Böylece aynı model
farklı değerlerle birden çok kez kullanılabilir.

**Dosya → Örnekler → Parametreli RC alçak geçiren bloklar** devresini
açın. İki blok da aynı `rclp` modelini kullanır:

```
.subckt rclp in out PARAMS: fc=1k r=10k
R1 in out {r}
C1 out 0 {1/(2*pi*fc*r)}
.ends rclp
```

`fc` köşe frekansı, `r` seri dirençtir. Kondansatörün değeri bu ikisinden
hesaplanır. X1 varsayılan değerleri kullanır (fc = 1 kHz). X2 seçiliyken
Özellikler panelinde **fc** kutusunda `10k` yazar. Boş bırakılan **r**
kutusu modeldeki varsayılan değeri (10k) gösterir. Bir kutuyu
boşaltırsanız parametre varsayılan değerine döner. RL1 ve RL2, osiloskop
probu gibi 1 MΩ'luk yüklerdir.

![Parametreli bloklar ve X2'nin parametreleri](../screenshots/desktop-tr-param.png)

Örnek açılınca 10 Hz ile 1 MHz arasında AC tarama çalışır:

![İki süzgecin Bode diyagramı](../screenshots/desktop-tr-param-bode.png)

**Beklenen sonuç:**

| | v(out1), fc = 1 kHz | v(out2), fc = 10 kHz |
|---|---|---|
| −3 dB frekansı | ≈ 1,01 kHz | ≈ 10,1 kHz |
| 1 kHz'de | −3,05 dB, −44,7° | −0,13 dB, −5,65° |
| 10 kHz'de | −20,04 dB, −84,2° | −3,05 dB, −44,7° |

Köşe frekansları fc'nin yaklaşık %1 üstündedir, çünkü kondansatörü
10 kΩ değil, R ∥ RL = 9,9 kΩ sürer. Köşenin üstünde kazanç her on katta
20 dB düşer.

**Sorular:**

1. fc = 1 kHz ve r = 10 kΩ için C1'i elle hesaplayın:
   1 / (2π · fc · r) ≈ 15,9 nF.
2. X2'nin **fc** kutusuna `100k` yazın ve AC taramayı yeniden çalıştırın.
   Köşe ≈ 101 kHz'e kayar. Kutuyu boşaltınca X2 varsayılan 1 kHz'e döner
   ve iki eğri üst üste biner.
3. X1'in **r** değerini `1k` yapın. fc değişmediği hâlde köşe neden
   1,01 kHz'den ≈ 1,001 kHz'e iner? İpucu: R ∥ RL.

Konsoldan aynı işler:

```
document.load_example {"name": "param_lowpass"}
schematic.set_value {"ref": "X2", "params": {"fc": 100e3}}
sim.run_ac {"sweep": "dec", "points": 20, "fstart": 10, "fstop": 1e6}
schematic.set_value {"ref": "X2", "params": {"fc": null}}
schematic.list_subcircuits {}
```

#### Parametreler ve ifadeler (kısa başvuru)

* `.param kazanc=11 rg=1k rf={(kazanc-1)*rg}` bütün devrenin
  parametrelerini tanımlar. Bir parametre, tanımlandığı satırdan önce de
  kullanılabilir. Aynı ad iki kez tanımlanırsa sonuncusu geçerlidir.
* `.subckt ad portlar PARAMS: a=1 b={a*2}` alt devrenin parametrelerini ve
  varsayılan değerlerini verir. `X1 düğümler ad a=5` satırı bloğun
  değerini verir, verilmeyenler varsayılan değeri alır. Varsayılanlar ve
  alt devre içindeki `.param` satırları bloğun değerlerini görür.
* Değerlerde `{ifade}` ya da `'ifade'` kullanılır. İfadelerde sayılar
  (`4.7k`, `1meg`, `10u`), `+ - * /`, üs için `^` ya da `**`,
  karşılaştırmalar (`== != < <= > >=`), `&& || !`, `koşul ? a : b` ve
  `abs sqrt exp ln log log10 sin cos tan asin acos atan sinh cosh tanh
  floor ceil int sgn pow pwr min max` fonksiyonları vardır. `log` doğal
  logaritmadır, `pi` π sayısıdır.
* ngspice'ın parametrelerinde `pi` yoktur. Dosyayı ngspice ile de
  çalıştıracaksanız `.param pi=3.141592653589793` satırını ekleyin.
* Sıfıra bölme ya da tanımsız bir parametre gibi hatalar satır
  numarasıyla bildirilir.

### Alıştırma 15: Davranışsal kaynak ile AM modülatörü (B kaynağı)

Bazı parçaları anlatmanın en kısa yolu bir **formüldür**: çarpıcı,
sınırlayıcı, karesini alan devre gibi. SPICE'ta bunun için **B kaynağı**
(davranışsal kaynak) vardır: `B1 çıkış 0 V=ifade` bir gerilim kaynağı,
`B1 a b I=ifade` bir akım kaynağıdır. İfade devredeki gerilimleri
(`v(a)`, `v(a,b)`), bir gerilim kaynağının akımını (`i(v1)`), zamanı
(`time`) ve parametreleri okuyabilir. Üreticilerin op-amp ve regülatör
modellerinde de sık kullanılır.

**Dosya → Örnekler → AM modülatörü** devresini açın. X1 bloğu `vmul`
modelini kullanır:

```
.subckt vmul x y out PARAMS: k=1
B1 out 0 V=k*v(x)*v(y)
.ends vmul
```

V1, genliği 1 V olan 10 kHz'lik **taşıyıcıdır**. V2, 1 V'luk bir DC
değerin üstüne eklenmiş 0,5 V genlikli 500 Hz'lik **modülasyon**
sinyalidir. Blok ikisini çarpar. Çıkış, zarfı 0,5 V ile 1,5 V arasında
gidip gelen 10 kHz'lik bir sinyaldir (modülasyon indeksi %50). RL, çıkışı
yükleyen 10 kΩ'luk dirençtir.

![AM modülatörü ve çarpıcı blok](../screenshots/desktop-tr-am.png)

Örnek açılınca 2 ms'lik geçici analiz çalışır:

![Osiloskopta AM sinyali](../screenshots/desktop-tr-am-scope.png)

**Beklenen sonuç:**

| Zaman | Ne olur | v(out) |
|---|---|---|
| 0,525 ms | Taşıyıcının tepesi zarfın tepesine denk gelir | ≈ 1,498 V |
| 1,525 ms | Taşıyıcının tepesi zarfın dibine denk gelir | ≈ 0,502 V |
| 0 … 2 ms | En büyük \|v(out)\| | ≈ 1,5 V |

**Sorular:**

1. Zarf 1 + 0,5 · sin(2π · 500 Hz · t) volttur. En büyük ve en küçük
   değerini hesaplayın: 1,5 V ve 0,5 V.
2. X1'in **k** kutusuna `2` yazın ve analizi yeniden çalıştırın. Çıkış iki
   katına çıkar (tepe ≈ 3 V).
3. V2'nin genliğini 1 V yapın (%100 modülasyon). Zarf hangi anda sıfıra
   iner? (İpucu: sin(2π · 500 · t) = −1, yani t = 1,5 ms.)

Konsoldan aynı işler:

```
document.load_example {"name": "am_modulator"}
schematic.set_value {"ref": "X1", "params": {"k": 2}}
sim.run_tran {"tstop": 0.002, "tstep": 1e-6}
```

#### Davranışsal kaynaklar (kısa başvuru)

* `B1 n+ n- V=ifade` gerilim kaynağıdır. `B1 n+ n- I=ifade` akım
  kaynağıdır; akım n+ ucundan kaynağın içinden n- ucuna akar.
* `E1 n+ n- VALUE={ifade}` ve `G1 n+ n- VALUE={ifade}` (ya da `CUR=`)
  aynı işi E ve G adlarıyla yapar.
* İfadede `v(a)`, `v(a,b)`, `i(v1)` (gerilim kaynağının, bobinin ya da
  E/H kaynağının akımı), `time` (saniye), `temper` (°C), parametreler ve
  Alıştırma 14'teki bütün fonksiyonlar kullanılabilir. Bunlara ek olarak
  `u(x)` birim basamaktır (x > 0 ise 1), `uramp(x)` rampadır (x > 0 ise x).
* Üs alma ngspice'taki gibidir: `x^y` ve `x**y` tabanın mutlak değerini
  kullanır, yani (−2)^3 = 8 olur. B kaynağında `pow(x,y)` = |x|^y'dir ve
  `pwr(x,y)` işareti korur (−8). Parametrelerde tersidir: `pow` işareti
  korur, `pwr` = |x|^y. Tek kuvvetler için en güvenlisi `x*x*x` yazmaktır.
* `.func ad(x, y) {ifade}` kendi fonksiyonunuzu tanımlar. Fonksiyon,
  çağrıldığı yerde açılır. Bir alt devrenin içinde tanımlanan fonksiyon
  yalnızca o alt devrede geçerlidir.
* `E1 out 0 POLY(2) a 0 b 0 k0 k1 k2 k3 k4 k5` çıkışı
  k0 + k1·va + k2·vb + k3·va² + k4·va·vb + k5·vb² yapar. G aynı
  biçimdedir. F ve H'de düğüm çiftleri yerine kaynak adları yazılır:
  `H1 o 0 POLY(1) Vsense 0 100`.
* AC analizinde B kaynağı çalışma noktasındaki eğimiyle doğrusallaştırılır.
* B kaynağını şemaya doğrudan da koyabilirsiniz (aşağıda). SPICE
  dosyasındaki B, POLY, F ve H kaynakları içe aktarılınca bu parçaya
  dönüşür.

#### Şemada davranışsal kaynak parçası

Parça kütüphanesinin **Bağımlı kaynaklar** bölümünde iki parça vardır:
**Davranışsal gerilim kaynağı (B, ifade)** ve **Davranışsal akım kaynağı
(B, ifade)**. Değerleri bir ifadedir. Parçayı seçince Özellikler
panelindeki **İfade** kutusuna formülü yazarsınız.

**Dosya → Örnekler → Yumuşak sınırlayıcı** devresini açın. R1 ve C1,
1 kHz'lik sinüsü süzer (kablo adı `f`). B1'in ifadesi `2*tanh(3*v(f))`
olduğu için çıkış ±2 V'u geçemez, köşeleri yuvarlatılmış bir kareye
benzer.

![Davranışsal kaynak parçası ve İfade kutusu](../screenshots/desktop-tr-bsource.png)

![Sınırlayıcının girişi ve çıkışı](../screenshots/desktop-tr-bsource-scope.png)

**Beklenen sonuç** (2 ms'den sonra, sinyal oturunca):

| | Tepe değeri |
|---|---|
| v(f) | ≈ 0,847 V (1 / √(1 + (2π · 1 kHz · 1 kΩ · 100 nF)²)) |
| v(out) | ≈ 1,975 V (2 · tanh(3 · 0,847)) |

**Sorular:**

1. İfadeyi `1.5*tanh(v(f))` yapın. Tepe değeri ≈ 1,035 V olur. Neden
   artık sinüse çok daha yakın?
2. İfadeye bir yazım hatası yapın, örneğin `2*tanh(3*v(f)`. Değer kabul
   edilmez ve Çıktı panelinde parantezin kapanmadığı yazar.
3. `2*v(yok)` yazın ve simülasyonu çalıştırın. Hata, `yok` adlı kabloya
   hiçbir parçanın bağlı olmadığını söyler.

İpuçları:

* İfadede kullanacağınız kablolara bir ad verin: kabloya tıklayın ve
  Özellikler panelindeki **Düğüm adı** kutusuna yazın. Adsız kabloların
  otomatik adları (N1, N2 …) devre değişince değişebilir.
* Bir kablonun adı ancak en az iki pin arasında bir kablo varken vardır.
  Yalnızca ölçülen bir kaynak ucunu (örneğin tek başına duran bir DC
  kaynağı) bir yük direncine bağlayın.
* Akım kaynağında akım 1. pinden kaynağın içinden 2. pine akar.

Konsoldan aynı işler:

```
document.load_example {"name": "soft_limiter"}
schematic.set_value {"ref": "B1", "value": "1.5*tanh(v(f))"}
sim.run_tran {"tstop": 0.003, "tstep": 2e-6}
schematic.add_component {"kind": "behavioural_current", "value": "1m*v(out)"}
schematic.label_wire {"a": "R1.2", "b": "C1.1", "net": "filt"}
```

### Alıştırma 16: Model dosyaları ve köşe kütüphanesi (.include, .lib)

Üreticiler parça modellerini ayrı dosyalarda verir. Bir devre dosyası bu
dosyaları `.include dosya` ile tamamen, `.lib dosya bölüm` ile de bir
**bölümünü** okur. Bölümler genellikle köşeleri (corner) ayırır: tipik
değerler, en kötü durum, ağır yük gibi. Bu alıştırma, bir zener
regülatörünü iki köşede çalıştırır.

Bir klasör açın (örneğin `regulator`) ve içine bir `models` klasörü
koyun. Üç dosya yazın. Hepsi depoda `examples/spice/zener_corners`
klasöründe de var.

`regulator.cir`:

```
Zener regulator with corner models
V1 in 0 12
R1 in out 470
.lib models/corners.lib typ
D1 0 out dz5v1
RL out 0 {rload}
.op
.end
```

`models/corners.lib`:

```
.lib typ
.param rload=1k
.include zener.inc
.endl typ
.lib heavy
.param rload=220
.include zener.inc
.endl heavy
```

`models/zener.inc`:

```
.model dz5v1 D(IS=1e-14 RS=5 BV=5.1 IBV=1m)
```

**Dosya → Aç…** penceresinde `regulator.cir` dosyasını seçin ya da
**Dosya → Yol ya da bağlantı aç…** kutusuna dosyanın yolunu yazın. Parçalar
şemaya yerleşir ve çalışma noktası hesaplanır.

![Aç kutusu](../screenshots/desktop-tr-include-open.png)

![Model dosyasından okunan zener regülatörü](../screenshots/desktop-tr-include.png)

**Beklenen sonuç:**

| Köşe | RL | v(out) |
|---|---|---|
| `typ` | 1 kΩ | ≈ 5,204 V (zener regüle ediyor) |
| `heavy` | 220 Ω | ≈ 3,826 V (12 V · 220 / 690: zener iletimde değil) |

**Sorular:**

1. `regulator.cir` içinde `typ` yerine `heavy` yazıp dosyayı yeniden açın.
   Çıkış neden 5,1 V'un altına düştü? R1 üzerinden ne kadar akım
   geçebilir, yük ne kadar istiyor?
2. Bölüm adını `worst` yapın. Hata, `models/corners.lib` dosyasında
   `worst` adlı bölüm olmadığını ve bunun 4. satırdaki kart olduğunu
   söyler.
3. `zener.inc` dosyasındaki BV değerini 4.7 yapın. Hangi köşe değişir?

İpuçları:

* Yollar, kartın yazıldığı dosyanın klasörüne göredir: `corners.lib`
  içindeki `zener.inc`, `models` klasöründe aranır. Boşluk içeren yolları
  tırnak içine alın: `.include "my models/op.lib"`.
* Güvenlik için yalnızca açılan dosyanın klasöründeki ve alt
  klasörlerindeki dosyalar okunur; `../` ile ya da kısayol (link) ile
  dışarı çıkan yollar reddedilir.
* Dosyada tanımlı modeller ve alt devreler içe aktarılan tasarıma
  kopyalanır. Tasarımı `.json` olarak kaydedince model dosyaları artık
  gerekmez. Büyük bir üretici kütüphanesinden yalnızca devrenin kullandığı
  alt devreler ve modeller saklanır.
* Kopyalanıp yapıştırılan netlistte (Aç kutusu dışında) ve tarayıcı
  sürümünde `.include` / `.lib` okunamaz; dosyanın metnini kartın yerine
  yapıştırın.

### Alıştırma 17: Parametre taraması (eğri ailesi)

Bir parçanın değeri değişince devrenin nasıl değiştiğini görmek için aynı
analizi birkaç değerle çalıştırıp eğrileri üst üste çizebilirsiniz.

**Dosya → Örnekler → RC alçak geçiren süzgeç** devresini açın. Sonra
**Simülasyon → Parametre taraması…** penceresinde:

* **Değişen parça:** C1
* **Değerler:** `100n 1u 10u`
* **Analiz:** Geçici durum
* **Sinyal:** v(out)

**Taramayı çalıştır** düğmesine basın. Osiloskopta her değer için bir
eğri çizilir. Eğri adları değeri de söyler: `v(out) #2 C1=1u`.

![Parametre taraması penceresi](../screenshots/desktop-tr-step-window.png)

![Üç kondansatör değeri için basamak cevabı](../screenshots/desktop-tr-step-scope.png)

**Beklenen sonuç** (imleç 1 ms'de, v(out) = 5 V · (1 − e^(−t/RC))):

| C1 | RC | v(out), t = 1 ms |
|---|---|---|
| 100 nF | 0,1 ms | ≈ 5,000 V |
| 1 µF | 1 ms | ≈ 3,161 V |
| 10 µF | 10 ms | ≈ 0,476 V |

**Sorular:**

1. Değişen parça olarak R1'i seçip değerleri `1k 2.2k 4.7k` yapın. Hangi
   eğri en yavaş yükselir? Neden?
2. **Gerilim bölücü** örneğini açın, bir direnci seçip analiz olarak
   **Değere göre çalışma noktası**nı seçin. DC tarama sekmesinde çıkış
   gerilimi direncin değerine göre çizilir. Aynı eğriyi **DC tarama…**
   penceresinde direnci "Taranan kaynak ya da direnç" olarak seçerek de
   elde edin.
3. **Diyot akım-gerilim eğrisi** örneğinde değişen parça olarak
   **Sıcaklık (°C)**, değerler `-40 27 125`, analiz **DC tarama**,
   sinyal `i(d1)` seçin. Aynı gerilimde hangi sıcaklıkta daha çok akım
   geçer?

İpuçları:

* En çok 32 değer yazılabilir; değerler boşluk ya da virgülle ayrılır.
* Tarama tasarımı değiştirmez: C1 yine 1 µF kalır.
* Bir eğrinin adına tıklayarak onu gizleyebilirsiniz.
* SPICE dosyasında `.dc R1 1k 10k 1k` bir direnci tarar (ngspice'taki
  gibi). `.step` kartı ngspice'ta yoktur, burada da okunmaz; onun yerine
  bu pencereyi ya da `sim.step` komutunu kullanın.

Konsoldan aynı iş:

```
sim.step {"ref": "C1", "values": [1e-7, 1e-6, 1e-5], "analysis": "sim.run_tran", "params": {"tstop": 0.005}, "signals": ["v(out)"]}
```

### Alıştırma 18: Gövde etkisi (4 uçlu MOSFET)

Ayrık MOSFET'lerde gövde (bulk, B) içeride kaynağa bağlıdır. Tümleşik
devrelerde ise bütün NMOS'ların gövdesi çoğu zaman toprağa bağlıdır. Kaynak
gerilimi yükseldikçe kaynak-gövde gerilimi V_SB artar ve eşik gerilimi
yükselir: **gövde etkisi**. Parça kütüphanesindeki **NMOS transistör, 4
uçlu (gövde B)** ve **PMOS transistör, 4 uçlu** parçalarının gövde ucu
ayrıdır.

**Dosya → Örnekler → Gövde etkisi (4 uçlu MOSFET)** devresini açın. İki
kaynak izleyici aynı kapı gerilimini alır. M1'in gövdesi kaynağına (3 uçlu
parça), M2'ninki toprağa (4 uçlu parça, sağdaki B ucu) bağlıdır. V1 0'dan
5 V'a taranır.

![Gövde uçlu MOSFET ile iki kaynak izleyici](../screenshots/desktop-tr-mos4.png)

![İki çıkışın kapı gerilimine göre değişimi](../screenshots/desktop-tr-mos4-dc.png)

**Beklenen sonuç** (V1 = 3 V'ta imleç):

| | Gövde | Çıkış |
|---|---|---|
| M1 | kaynakta (V_SB = 0) | v(s1) ≈ 1,645 V |
| M2 | toprakta (V_SB = v(s2)) | v(s2) ≈ 1,433 V |

M2'nin eşiği V_T = VTO + γ (√(PHI + V_SB) − √PHI) ile
0,8 + 0,4 · (√(0,7 + 1,433) − √0,7) ≈ 1,05 V'a çıkar; bu yüzden çıkışı
daha düşüktür.

**Sorular:**

1. Akımlar görünümüne geçin. Hangi transistörden daha az akım geçer?
   R1 ve R2 aynı olduğuna göre neden?
2. M2'nin B ucunu topraktan ayırıp kendi S ucuna bağlayın. v(s2) neden
   v(s1)'e eşit olur?
3. M2'nin B ucunu hiçbir yere bağlamadan simülasyonu çalıştırın. Hata,
   M2.B pininin bağlı olmadığını söyler: gövdesi boşta bir MOSFET
   tanımsızdır.

İpuçları:

* M kartında gövde dördüncü düğümdür: `M2 dd2 g s2 0 nm`. Gövdesi
  kaynağından farklı bir düğüme bağlı M kartları içe aktarılınca 4 uçlu
  parça olarak açılır.
* PMOS'un gövdesi genellikle en yüksek gerilime (VDD) bağlanır.

### Alıştırma 19: Kısa kanal etkileri (MOSFET seviye 3)

Seviye 1 modeli (Shichman-Hodges) uzun kanallı transistörler içindir:
doymada akım (V_GS − V_T)² ile büyür ve drenaj gerilimiyle neredeyse hiç
değişmez. Kanal boyu 1–2 µm'ye inince başka etkiler öne çıkar: taşıyıcı
hızı doyar (VMAX), kapı alanı hareketliliği düşürür (THETA), drenaj
gerilimi eşiği düşürür (ETA) ve doymada etkin kanal kısalır (KAPPA).
SPICE **seviye 3** modeli bunları ölçülebilir parametrelerle anlatır;
yaklaşık 1 µm'lik CMOS süreçlerinin model kartlarının çoğu bu seviyededir.

**Dosya → Örnekler → Kısa kanal: seviye 1 ve seviye 3 MOSFET** devresini
açın. Aynı NMOS parçasının iki kopyası aynı kapı (V1 = 3 V) ve drenaj
kaynağını (V2) paylaşır. M1 seviye 1'de kalır. M2'yi seçince denetçide
**level = 3** ve kısa kanal parametreleri görünür (diğer parametreleri
göster kutusu): theta = 0,06, eta = 0,05, kappa = 0,3, vmax = 1,5·10⁵ m/s,
xj = 0,2 µm, nsub = 1,5·10¹⁶ cm⁻³. VTO, KP, GAMMA, PHI ve TOX iki parçada
aynıdır. V2 0'dan 5 V'a taranır; DC tarama sekmesi drenaj akımlarını
gösterir.

![Aynı NMOS parçası seviye 1 ve seviye 3 modelle](../screenshots/desktop-tr-mos3.png)

![İki transistörün çıkış eğrileri](../screenshots/desktop-tr-mos3-dc.png)

**Beklenen sonuç** (V2 = 5 V'ta imleç):

| | Model | Drenaj akımı |
|---|---|---|
| M1 | seviye 1 | id(M1) ≈ 2,662 mA |
| M2 | seviye 3 | id(M2) ≈ 1,685 mA |

M2 aynı VTO ve KP ile M1'in akımının yalnızca üçte ikisini verir: hız
doyması ve hareketlilik düşüşü. Doymadan sonra M2'nin eğrisi belirgin
biçimde yükselmeye devam eder (V2 = 3 V'tan 5 V'a %15; M1'de
lambda = 0,02 ile yalnızca %4): kanal kısalması ve drenajın eşiği
düşürmesi.

**Sorular:**

1. M2'nin vmax değerini 0 yapın (hız doyması yok). V2 = 5 V'ta id(M2)
   kaç olur? Neden M1'den bile fazladır? (≈ 3,137 mA: kappa ve eta
   akımı artırmayı sürdürür.)
2. M2'nin level değerini yeniden 1 yapın. İki eğri neden tam üst üste
   biner? (Seviye 1, seviye 3 parametrelerini kullanmaz; lambda ise iki
   parçada da 0,02'dir.)
3. level = 2 yazıp simülasyonu çalıştırın. Hata mesajı ne der?

İpuçları:

* Üreticilerin seviye 3 model kartları (`.model ... NMOS(LEVEL=3 ...)`)
  **Dosya → Aç** ile .cir dosyasından ya da bir alt devre modeli olarak
  yüklenebilir. NSUB verilen bir kartta VTO ve PHI de verilmelidir;
  GAMMA verilmemişse NSUB'dan hesaplanır.
* Seviye 3'te LAMBDA yoktur; kanal boyu modülasyonu KAPPA ve NSUB ile
  gelir.
* RSH (Ω/kare) ve NRD/NRS (kare sayısı, varsayılan 1) drenaja ve kaynağa
  seri direnç ekler; RD/RS verilmişse onlar kullanılır.
* AC analizinde CircuitCraft seviye 3'ün tam türevlerini kullanır.
  ngspice'ın küçük sinyal iletkenlikleri yaklaşıktır; bu yüzden AC
  kazançları birkaç yüzde farklı çıkabilir. DC tarama ve geçici durum
  sonuçları ngspice ile aynıdır.

### Alıştırma 20: Röle, lamba ve sigorta

Parça kütüphanesindeki **Anahtarlar, röleler ve elektromekanik**
grubunda tek yollu anahtar, buton, iki yollu (komütatör) anahtar, 5 V ve
12 V bobinli röle, sigorta, iki lamba ve küçük bir DC motor vardır.
Gerilim kontrollü anahtar (SPICE `S` elemanı) **Bağımlı kaynaklar**
grubundadır. Bu parçaların değerleri gerçek ürünlerdeki gibi yazılır:

| Parça | Değer | Ne anlatır |
|---|---|---|
| Röle | `5V`, `12V` | Bobinin anma gerilimi. Bobin 0,36 W çeker, L/R = 2 ms; kontak anma geriliminin %75'inde çeker, %10'unda bırakır. |
| Sigorta | `1A` | Anma akımı. Soğuk direnç 0,1 V / anma akımı; anma akımının 2 katının üstünde ısınır, I²t = (anma akımı)² × 1 s olunca erir ve açık kalır. |
| Lamba | `12V 5W` | Anma gerilimi ve gücü. Soğuk filamanın direnci sıcağın 1/10'udur; ısınma zaman sabiti 50 ms. |
| DC motor | (değer yok) | Endüvi direnci ve endüktansı, moment sabiti, eylemsizlik ve sürtünme; hız `v(M1.rpm)` sinyalinde, devir/dakika olarak okunur. |

Denetçi her parametrenin simülasyonda kullanılan değerini gösterir; röle
ve sigortada bu değerler parçanın değerinden hesaplanır (5 V röle için
bobin direnci 69,4 Ω). Anahtar ve butonun **Kapalı** / **Basılı**
parametresi 1 ya da 0'dır; iki yollu anahtarda **Konum** 1 ya da 2'dir.
Kullanılmayan bir kontak ucu (röledeki NC gibi) boş bırakılabilir.

**Dosya → Örnekler → Röle ve iki lamba** devresini açın. V1, K1 rölesinin
bobinine t = 10 ms'den itibaren 100 ms süren 5 V'luk bir darbe verir.
+12V hattı F1 sigortasından geçip rölenin ortak ucuna (COM) gelir. Röle
bırakıkken normalde kapalı kontak (NC) küçük sinyal lambası LA2'yi
(12 V 1 W), çekince normalde açık kontak (NO) LA1'i (12 V 5 W) yakar.

![Röle, sigorta ve iki lamba](../screenshots/desktop-tr-relay.png)

![Lamba akımları: LA1'in ani akımı ve LA2'nin geri dönüşü](../screenshots/desktop-tr-relay-scope.png)

**Beklenen sonuç** (Osiloskop, Akımlar):

| Olay | Zaman | Değer |
|---|---|---|
| Röle çeker (bobin akımı %75'e ulaşır) | ≈ 12,8 ms (darbeden 2 ms × ln 4 sonra) | LA2 söner, LA1 yanar |
| LA1'in ani akımı (soğuk filaman) | hemen | i(la1) ≈ 3,9 A, anma akımının (0,42 A) ≈ 9 katı |
| LA1 darbenin sonunda | ≈ 109 ms | i(la1) ≈ 0,48 A: filaman hâlâ ısınıyor |
| Röle bırakır (bobin akımı %10'a iner) | ≈ 114,8 ms (darbe bittikten 2 ms × ln 10 sonra) | LA1 söner, LA2 yeniden yanar |

Sigorta 1 A'dir ve ani akıma dayanır: i(f1) her an yanan lambanın akımına
eşittir. Rölenin bobin akımı, kontak akımları ve lambaların ısıl
düğümleri de kaydedilir (`i(k1.lcoil)`, `v(la1.th)` …); osiloskopta gizli
başlarlar, adlarına tıklayınca görünürler.

**Sorular:**

1. F1'in değerini `0.25A` yapıp simülasyonu yeniden çalıştırın. LA1'in
   sürekli akımı (0,42 A) sigortanın erime akımının (0,5 A) altında
   olduğu hâlde sigorta neden ≈ 28 ms'de atar? `0.3A` ile ne olur?
   (Ani akımın I²t'si yeter; 0,3 A sigorta dayanır.)
2. K1'in değerini `12V` yapın. Röle neden hiç çekmez? (Bobine yalnızca
   5 V gelir; 12 V rölenin çekme gerilimi 9 V'tur.)
3. LA1'in **Sıcak/soğuk direnç oranı** parametresini 1 yapın. Ani akım ne
   olur? (Kaybolur: akım baştan 0,42 A'dir.)

İpuçları:

* Bir sigorta bir simülasyon içinde atar; bir sonraki çalıştırma onu
  yeniden sağlam başlatır. Baştan atık bir sigorta için **Atık**
  parametresini 1 yapın.
* Röle kontakları çekerken ve bırakırken sıçramaz (kontak zıplaması yok);
  kontakların açık direnci 1 GΩ'dur.
* SPICE dışa aktarmada röle, lamba ve motor kendilerini oluşturan R, L,
  C, B, E, F ve S elemanlarına açılır; sigorta soğuk direnci olarak
  yazılır (SPICE'ta sigorta yoktur).

### Alıştırma 21: Canlı simülasyon

Şimdiye kadarki analizler bir kez çalışıp sonucu gösterdi. **Canlı
simülasyonda** devre gerçek zamanlı çalışır: şemadaki anahtarlara
tıkladığınızda devre hemen tepki verir, LED ve lambalar yanar, motor
döner, gerilim kutucukları sürekli güncellenir.

**Dosya → Örnekler → Anahtarlar, röleler ve canlı simülasyon → Canlı
panel** devresini açın. Bütün anahtarlar açıktır:

* **S1** LED1'i R1 (560 Ω) üzerinden yakar,
* **S2** M1 motorunu çalıştırır,
* **S3** bir butondur: basılı tuttuğunuz sürece 12 V'luk K1 rölesi çeker
  ve kontağı LA1 lambasını (12 V 5 W) F1 sigortası üzerinden yakar.
* D1 ve D2 **serbest geçiş diyotlarıdır**: anahtar açılınca bobinin ve
  motor sargısının akımı bu diyotlar üzerinden söner, kontakta kıvılcım
  (çok yüksek gerilim) oluşmaz.

Araç çubuğundaki **Canlı simülasyon** düğmesine (içinde üçgen olan
daire) ya da **F6**'ya basın. Düğme basılı kalır, yanında hız seçimi ve
simülasyon zamanı (t = …) görünür. Şimdi S1'e ve S2'ye tıklayın, S3'ü
basılı tutun.

![Canlı simülasyon: yanan LED ve lamba, çeken röle, dönen motor](../screenshots/desktop-tr-live-panel.png)

**Beklenen sonuç:**

| Ne yaptınız | Ne olur |
|---|---|
| S1'e tıklayın | LED1 kırmızı yanar; `led` neti ≈ 1,94 V, akım ≈ 18 mA (tam parlaklığın %90'ı) |
| S2'ye tıklayın | M1 hızlanır; yaklaşık yarım saniyede ≈ 22 200 devir/dakikaya ulaşır (motorun solunda yazar), sargıdaki işaret döner |
| S3'ü basılı tutun | K1'in bobini mavi dolar, kontağı NO'ya geçer, LA1 sarı yanar |
| S3'ü bırakın | Röle bırakır, LA1 söner; `coil` neti bir an ≈ −0,7 V'a iner (D1 iletir) |

Osiloskop sekmesi canlı simülasyonun son birkaç saniyesini gösterir.
**Akımlar**'ı seçin: motor çalışırken ve lamba yanarken çekilen ani
akımları (motorda ≈ 6 A, lambada 3–4 A) görürsünüz.

![Canlı osiloskop: motorun ve lambanın ani akımları](../screenshots/desktop-tr-live-scope.png)

**Sorular:**

1. Hızı **1:100** yapın ve S3'e kısa bir süre basın. Röle neden hemen
   çekmiyor? (Bobin akımı L/R = 2 ms'lik zaman sabitiyle yükselir;
   1:100 hızda bu 0,2 s gibi görünür.)
2. Canlı simülasyon çalışırken F1'i seçip değerini `0.25A` yapın, sonra
   S3'e basın. Ne olur? (Lambanın ani akımı sigortayı attırır; F1'in
   üstünde kırmızı bir çarpı belirir.)
3. Canlı simülasyon sürerken D1'i silin. Simülasyon neden t = 0'dan
   yeniden başlar? (Devrenin yapısı değişti; çıktı panelinde bunu söyleyen
   bir satır görünür.) Sonra S3'e basıp bırakın ve `coil` netine
   bakın. (Bobin akımı yolunu kaybeder: gerilim bir an yüz binlerce
   volta çıkar. Gerçek devrede bu kontakta kıvılcım, transistörlü bir
   sürücüde yanık transistör demektir.)

İpuçları:

* Canlı simülasyonda anahtarlara tıklamak onları **seçmez** ve
  **taşımaz**; taşımak için önce F6 ile durdurun. Anahtarın durumu
  belgeye kaydedilir ve **Geri al** ile geri alınabilir.
* Bir parçanın değerini canlı simülasyon sürerken değiştirebilirsiniz;
  yeni değer bir sonraki adımda etkili olur. Parça ya da kablo eklemek
  simülasyonu t = 0'dan yeniden başlatır.
* Başka bir analiz (çalışma noktası, geçici durum, AC, DC tarama)
  başlatmak ya da başka bir örnek açmak canlı simülasyonu durdurur.
* Hız 1:1 iken simülasyon zamanı gerçek zamanla birlikte ilerler;
  bilgisayar yetişemezse bir karede en fazla 0,1 s ilerler ve durum
  çubuğu seçilen hızın yüzde kaçına ulaşıldığını yazar.

### Alıştırma 28: Gerçek op-amp (yükselme hızı, çıkış sınırı)

Alıştırma 6'daki op-amp idealdi: besleme pini yoktu ve çıkışı istediği
gerilime istediği hızda gidebiliyordu. **Gerçek op-amp** parçası (kütüphanede
**Analog entegreler**) beş pinlidir: iki giriş, çıkış ve **V+**, **V−**
besleme pinleri. Değeri bir tür adıdır: LM741, LM358, TL072, NE5532 ya da
MCP6002. Tür seçilince veri sayfasındaki tipik değerler gelir.

**Dosya → Örnekler → Op-amp ve davranışsal kaynaklar → Gerçek op-amp:
yükselme hızı ve çıkış sınırı (LM741)** devresini açın. Bu bir gerilim
izleyicidir: ideal bir op-amp girişi aynen çıkışa verirdi. Giriş (`in`)
−5 V'tan 14 V'a sıçrar, 90 µs sonra geri döner. Besleme ±12 V'tur.

![LM741 gerilim izleyicinin cevabı](../screenshots/desktop-tr-opamp-slew.png)

**Beklenen sonuç:**

| Ne görülür | Değer | Neden |
|---|---|---|
| `out` bir rampa çizerek yükselir | ≈ 0,5 V/µs | LM741'in **yükselme hızı** (slew rate) sınırı |
| `out` 14 V'a hiç ulaşamaz | ≈ 10,93 V'ta durur | Çıkış, V+'nın 1 V altına kadar çıkabilir; 0,07 V da çıkış direncinde düşer |

**Sorular:**

1. **U1**'i seçin, denetçideki **Tür** listesinden **TL072**'yi seçin ve
   **F5**'e basın. Çıkış şimdi neden neredeyse dik yükselir? (TL072'nin
   yükselme hızı 13 V/µs'dir.) Çıkış bu kez kaç voltta durur? (≈ 10,43 V:
   TL072 raya LM741 kadar yaklaşamaz.)
2. Tepe değeri 10 V olan bir sinüsü bozmadan geçirmek için LM741 ile en
   yüksek frekans nedir? (f = SR / (2π·V) = 0,5 V/µs / 62,8 V ≈ 8 kHz.)
   V1'i 10 V, 20 kHz sinüs yapıp bitiş zamanını 200 µs seçerek
   çıkışın üçgene dönüştüğünü görün.
3. RL'yi `100` yapın. Çıkış neden 2,5 V'u geçemez? (Çıkış akımı 25 mA ile
   sınırlıdır.)

İpuçları:

* Besleme pinleri bağlanmazsa analiz hata verir. İki kaynak ve güç
  sembolleriyle (+12V, -12V) bağlamak en kolayıdır.
* Denetçide türün değerlerini tek tek değiştirebilirsiniz (GBW, SR, ofset
  gerilimi, kutuplama akımı, akım sınırı …). Listede olmayan bir tür adı
  yazarsanız girmediğiniz değerler LM741'inkiler olur.
* Modelde olmayanlar: besleme bastırma (PSRR), ortak mod bastırma (CMRR),
  giriş gerilim aralığı, ikinci kutup ve sıcaklıkla kayma.
* LM358, TL072, NE5532 ve MCP6002 kılıflarında iki op-amp vardır.
  PCB'de parça, kılıfın birinci op-amp'ını (1, 2, 3 numaralı bacaklar)
  kullanır; ikincisi boşta kalır.

### Alıştırma 29: Toleranslar ve Monte Carlo

Gerçek bir 10 nF kondansatör tam 10 nF değildir: ±%10 toleranslı olan
9 nF ile 11 nF arasında herhangi bir değerde gelebilir. 500 tane üretilen
bir devrede kaçı istediğiniz gibi çalışır? **Monte Carlo analizi** her
parçaya toleransı içinde rastgele bir değer verir ve analizi yüzlerce
kez tekrarlar.

**Dosya → Örnekler → Op-amp ve davranışsal kaynaklar → Toleranslar:
Sallen-Key süzgeci (Monte Carlo)** devresini açın. R1 ve R2 ±%1, C1 ve
C2 ±%10 toleranslıdır (denetçideki **Tolerans** alanı). 500 devre bir
iki saniyede hesaplanır.

![Monte Carlo sonucu: histogram ve eğri bandı](../screenshots/desktop-tr-monte-carlo.png)

Üstteki histogram −3 dB frekansının dağılımını gösterir: siyah çizgi nominal
devredir, kırmızı çizgiler kabul sınırlarıdır (1,05 kHz ve 1,2 kHz). Alttaki
grafikte 500 devrenin frekans cevabının içinde kaldığı bant vardır.

**Beklenen sonuç:**

| Ölçüm | Değer |
|---|---|
| Nominal −3 dB frekansı | ≈ 1,118 kHz |
| Standart sapma σ | ≈ 32 Hz |
| **Verim** (sınırların içindeki devreler) | %97,6 |
| Neye bağlı | C2 (korelasyon −0,99); C1 çok daha az, dirençler neredeyse hiç |

**Sorular:**

1. C1 ve C2'nin toleransını 5 yapın, **Simülasyon → Monte Carlo
   (toleranslar)…** penceresinde **Monte Carlo'yu çalıştır**'a basın.
   σ ve verim ne olur? (σ yarıya iner, ≈ 16 Hz; verim %100 olur.)
2. Daha pahalı %0,1'lik dirençler almak bu devreyi iyileştirir mi?
   ("Neye bağlı" listesine bakın.)
3. **Devre sayısı**nı 2000 yapın. Histogram neden daha düzgün görünür?

![Monte Carlo penceresi](../screenshots/desktop-tr-monte-carlo-window.png)

İpuçları:

* **Tohum** aynı kaldıkça aynı devreler üretilir; sonucunuzu arkadaşınız da
  aynen elde eder. Başka bir örneklem için tohumu değiştirin.
* **Normal** dağılımda tolerans üç standart sapma sayılır; **Düzgün**
  dağılımda bandın her yeri eşit olasılıklıdır (daha kötümser).
* Penceredeki direnç, kondansatör ve bobin toleransları, kendi toleransı
  girilmemiş parçalar içindir. Devrede gerçek op-amp varsa ofset gerilimi
  de değiştirilebilir (LM741 için en çok ±5 mV gibi).
* Analiz olarak çalışma noktası, geçici durum, AC ya da DC tarama
  seçilebilir; "seviyeyi geçtiği yer" ölçümü gecikme süresi için uygundur.

### Alıştırma 30: Gürültü analizi

Her direnç, içindeki elektronların ısıl hareketi yüzünden küçük bir gürültü
üretir: 1 kΩ için oda sıcaklığında ≈ 4 nV/√Hz. Transistörler ve op-amp'lar
da kendi gürültülerini ekler. Zayıf bir sinyali (mikrofon, sıcaklık
algılayıcı) yükseltirken bu gürültü sınırı belirler.

**Dosya → Örnekler → Op-amp ve davranışsal kaynaklar → Ön yükselteç
gürültüsü (NE5532, gürültü analizi)** devresini açın. Kazanç
1 + R2/R1 = 101'dir; RS = 1 kΩ sinyal kaynağının iç direncidir.

![Gürültü yoğunluğu ve parçaların payı](../screenshots/desktop-tr-noise.png)

Siyah eğri çıkıştaki toplam gürültü yoğunluğudur, renkli eğriler tek tek
parçaların katkısıdır. Düşük frekanslarda U1'in **1/f gürültüsü** baskındır,
100 kHz'ten sonra op-amp'ın kazancıyla birlikte gürültü de düşer.

**Beklenen sonuç:**

| Ölçüm | Değer |
|---|---|
| Çıkıştaki toplam gürültü (1 Hz … 1 MHz) | ≈ 253 µV RMS |
| Girişe indirgenmiş yoğunluk, 1 kHz | ≈ 6,71 nV/√Hz |
| Paylar | U1 %58,6; RS %37,7; R1 %3,7; R2 ve RL ≈ 0 |

**Sorular:**

1. U1'in türünü LM741 yapıp **Simülasyon → Gürültü analizi…** ile
   tekrarlayın. **Girişe indirgenmiş** seçiliyken 1 kHz'teki değer ne oldu?
   (≈ 22,3 nV/√Hz: ses devrelerinde neden NE5532 kullanıldığını gösterir.)
2. RS'yi `100k` yapın ve NE5532 ile TL072'yi karşılaştırın. Bu kez hangisi
   daha sessiz? (TL072 ≈ 45, NE5532 ≈ 81 nV/√Hz. Yüksek dirençli kaynakta
   op-amp'ın **akım gürültüsü** önem kazanır; FET girişli TL072'ninki çok
   küçüktür.)
3. R2'nin direnci R1'in 100 katı, ama gürültü payı neden daha küçük?
   (R1'in gürültüsü R2/R1 = 100 kat yükseltilir, R2'ninki olduğu gibi
   çıkar.)

İpuçları:

* Gürültü yoğunluğunun birimi V/√Hz'dir. Toplam (RMS) değer, yoğunluğun
  karesinin frekans aralığı boyunca toplanıp karekökünün alınmasıdır.
* Dirençler, diyotlar, transistörler, anahtarlar ve gerçek op-amp gürültü
  üretir. İdeal op-amp, kontrollü ve davranışsal kaynaklar gürültüsüzdür.
* Diyot ve transistörlerde 1/f gürültüsü KF ve AF parametreleriyle açılır
  (varsayılan KF = 0: kapalı).
* SPICE dosyasındaki `.noise v(out) V1 dec 20 1 1meg` kartı okunur ve
  gürültü analizi olarak önerilir.

Konsoldan aynı işler:

```
sim.run_noise {"output": "v(out)", "input": "V1", "fstart": 1, "fstop": 1e6}
sim.monte_carlo {"analysis": "sim.run_op", "signals": ["v(out)"], "runs": 200, "tolerance": {"resistor": 5}}
```

### Alıştırma 31: Üreticinin model kartı (BSIM3)

Seviye 1 ve 3 modelleri bir transistörü birkaç sayıyla anlatır. Çip üreten
firmalar (İngilizcesi *foundry*) ise tasarımcılara yüzden fazla parametreli
**BSIM** model kartları verir. Kart bir **süreci** anlatır (ör. 0,35 µm
CMOS); her transistörün kendine ait değerleri yalnızca **W** ve **L**
gibi boyutlarıdır. CircuitCraft, 0,8 µm'den yaklaşık 0,13 µm'ye kadar olan
süreçlerde kullanılan **BSIM3v3** modelini (`LEVEL=8` veya `LEVEL=49`)
hesaplar.

**Dosya → Örnekler → Transistörler → BSIM3 model kartı: aynı W/L, iki farklı
boy** devresini açın. M1 ve M2 aynı `n035` kartını kullanır ve ikisinde de
W/L = 10'dur:

| | L | W |
|---|---|---|
| M1 | 0,35 µm | 3,5 µm |
| M2 | 3,5 µm | 35 µm |

Kapı gerilimi V1 = 3,3 V'tur; V2 akaç gerilimini 0'dan 3,3 V'a tarar. M1'i
seçip denetçide **Modeli düzenle…** düğmesine basınca kartın metnini
görürsünüz. (Bu kart gerçek bir üreticinin değildir; alıştırma için
yuvarlak sayılarla yazılmıştır.)

![BSIM3 kartı model penceresinde](../screenshots/desktop-tr-bsim3.png)

![Aynı W/L oranındaki iki transistörün çıkış eğrileri](../screenshots/desktop-tr-bsim3-dc.png)

**Beklenen sonuç** (V2 = 3,3 V'ta):

| | Akaç akımı |
|---|---|
| M1 (0,35 µm) | id(M1) ≈ 2,08 mA |
| M2 (3,5 µm) | id(M2) ≈ 3,98 mA |

Uzun kanal formülüne göre akım yalnızca W/L oranına bağlıdır, yani ikisi eşit
olmalıydı. Kısa kanalda ise elektronların hızı doyar (VSAT) ve M1 aynı
oranla yaklaşık yarı akım verir. M1'in eğrisi doymada da daha belirgin
biçimde yükselir.

**Sorular:**

1. M1 ve M2'nin **Model** kutusunda **Parçanın kendi parametreleri**ni seçip
   taramayı yineleyin. Akımlar ne oldu? (İkisi de ≈ 3,33 mA: seviye 1 modeli
   yalnızca W/L oranını görür.)
2. Örneği yeniden açın ve M1'i L = `1u`, W = `10u` yapın. Oran yine 10 iken
   akım neden artar? (≈ 3,08 mA: kanal uzadıkça hız doyması zayıflar.)
3. Örnekteki M1'de **Paralel transistör sayısı M** değerini 2 yapın. Akım kaç
   olur? (≈ 4,16 mA, tam iki katı.)

**Kendi kartınızı eklemek:** Parça kütüphanesinde **SPICE modeli ekle…**
düğmesine basın ve `.model` kartlarını yapıştırın. Metindeki bütün NMOS ve
PMOS modelleri belgeye kaydolur, kütüphanede listelenir ve 4 uçlu
(gövdesi ayrı) transistör olarak yerleştirilir. 3 uçlu parçalarda da
denetçideki **Model** kutusundan seçilebilir. Konsoldan:

```
schematic.define_mosfet_model {"text": ".model n1 NMOS LEVEL=49 VERSION=3.3 TOX=7.5n VTH0=0.5"}
```

İpuçları:

* Boyuta göre bölünmüş kartlar (`nch.1`, `nch.2` …) tek bir model (`nch`)
  olarak görünür; transistörün W ve L değerine uyan bölüm kendiliğinden
  seçilir. Hiçbir bölüme uymayan boyutta hata mesajı çıkar.
* Daha ince süreçlerin BSIM4 kartları (`LEVEL=14`/`54`) Alıştırma 33'tedir.
  BSIM3'ün 3.0 sürümü ve BSIM-SOI henüz desteklenmez; program bunu açıkça söyler, yaklaşık bir sonuç
  vermez.
* Üreticilerin kartları çoğunlukla gizlilik sözleşmesine bağlıdır. Kart
  tasarım dosyasının içinde saklandığı için dosyayı paylaşırken buna
  dikkat edin.
* AD, AS, PD ve PS (alan ve çevre) verilmezse jonksiyon kapasitesi
  hesaba katılmaz; hız ölçümlerinde bunları da girin.

### Alıştırma 32: Sayfalar (bir kez çizilen, çok kez kullanılan devre)

Büyük bir devre tek bir sayfaya sığmaz; aynı katı iki kez çizmek de hem
zaman alır hem de hataya açıktır (birini değiştirip ötekini unutmak
kolaydır). Profesyonel programlarda olduğu gibi devrenin bir parçasını
kendi **sayfasına** çizebilir, ana şemada onu bir **blok** olarak
kullanabilirsiniz. Buna **hiyerarşik şema** denir.

**1. Hazır örnek.** **Dosya → Örnekler → Op-amp ve davranışsal kaynaklar →
Sayfalar: iki kez kullanılan süzgeç katı** devresini açın. **Bode**
sekmesine bakın, sonra **Şema** sekmesine geçin. SH1 ve SH2 çift çerçeveli
iki bloktur; ikisi de `stage` adlı sayfayı açar.

![Ana şema: aynı sayfayı açan iki blok](../screenshots/desktop-tr-sheet-top.png)

SH1'e **çift tıklayın** (ya da seçip **PgDn**'ye basın). Bloğun içindeki
Sallen-Key süzgeci açılır. Şemanın üstündeki çubuk nerede olduğunuzu
gösterir: **Ana şema › SH1 (stage)**. **PgUp** ya da soldaki ok düğmesi
geri çıkarır.

![Bloğun sayfası: üstteki yol çubuğu, SH2 yeri ve çalışma noktası gerilimleri](../screenshots/desktop-tr-sheet-open.png)

* Altıgen **sayfa uçları** (IN, OUT) bloğun pinleridir.
* Toprak ve **güç sembolleri** (+12V, −12V) her sayfada aynı nettir;
  bloğa besleme pini koymak gerekmez.
* Öteki net adları yalnızca kendi sayfalarında geçerlidir. Simülasyonda
  içerideki parçalar ve netler yollarıyla anılır: `SH1.R1`, `SH2.R1`.
* Çubuktaki **2 yerde** listesinden SH1 ya da SH2'yi seçin. Çizim aynıdır,
  ama **Çalışma noktası** düğmesinin gösterdiği gerilimler seçilen yere
  aittir.

**2. Bir değişiklik, iki kat.** Sayfadayken **C1**'i seçip değerini `47n`
yapın ve **AC taraması** düğmesine basın.

**Beklenen sonuç:**

| | v(mid): SH1'in çıkışı | v(out): SH2'nin çıkışı |
|---|---|---|
| C1 = 22 nF: −3 dB frekansı | ≈ 1123 Hz | ≈ 923 Hz |
| C1 = 22 nF: 1 kHz'te | ≈ −2,03 dB | ≈ −4,06 dB |
| C1 = 47 nF: tepe | ≈ +1,7 dB | ≈ +3,5 dB |
| C1 = 47 nF: 1 kHz'te | ≈ −3,64 dB | ≈ −7,28 dB |

Tek bir C1 değiştirdiniz, ama iki kat da değişti. İki kat aynı olduğu için
v(out)'un dB değeri her frekansta v(mid)'inkinin iki katıdır.

**3. Kendi sayfanız.** **Dosya → Örnekler → Temel devreler → RC alçak
geçiren süzgeç** devresini açın.

1. **Şema** sekmesinde R1 ve C1'i seçin (sağdan sola çizilen bir kutuyla ya
   da Shift+tıkla) ve **Ctrl+G**'ye basın (**Düzen → Seçimden sayfa yap…**).
   Ad olarak `rc` yazıp Enter'a basın. İki parçanın yerini SH1 bloğu alır.

   ![Seçimden sayfa yapmak](../screenshots/desktop-tr-sheet-make.png)

2. Bloğun yalnızca `in` pini vardır, çünkü gruptan yalnızca o kablo (ve
   toprak) çıkıyordu. Çıkış pinini siz ekleyin: SH1'e çift tıklayın,
   kütüphanede `sayfa` arayıp **Sayfa ucu**nu alın, **R**'ye iki kez basın
   (180° dönmüş uç bloğun **sağında** yer alır), C1'in sağına tıklayın ve
   Esc'ye basın.
3. **Pin adı** kutusuna `OUT` yazın; ucu C1'in üst pinine bağlayın.
   **PgUp** ile geri çıkın: SH1'in artık bir OUT pini var.
4. Kütüphanede **Sayfalar** başlığı altındaki `rc`'ye tıklayıp SH1'in
   sağına ikinci bir blok koyun. SH1.OUT'u SH2.in'e bağlayın.
5. **AC taraması**na basın.

![İki RC bloğu art arda](../screenshots/desktop-tr-sheet-two.png)

**Beklenen sonuç** (1 kHz'te): v(sh1.out) ≈ −16,57 dB, v(sh2.out) ≈
−32,64 dB; v(sh2.out)'un −3 dB frekansı ≈ **59,6 Hz**. Bunlar bölüm 8'de
kopyala-yapıştırla kurulan iki katlı süzgecin sayılarıdır: sayfa yalnızca
çizimi düzenler, devre aynıdır.

**Sorular:**

1. Birinci örnekte iki kat birbirini yüklemez (v(out) = 2 · v(mid), dB
   olarak), `rc` bloklarında ise yükler. Neden? (Op-amp'ın çıkışı ikinci
   katı sürer; RC süzgecinin çıkışı ise 1 kΩ'luk bir kaynak gibi davranır.)
2. `rc` sayfasındaki C1'i `100n` yapın. Kaç kapasitör değişti? (İkisi de.
   Bir katın **kendi** değeri olsun isterseniz C1'i yalnızca o blok için
   değiştirin, Alıştırma 35.)
3. **PCB** sekmesinde **Şemadan güncelle**'ye basın. Kartta hangi parçalar
   var? (V1 ile SH1.R1, SH1.C1, SH2.R1, SH2.C1: her blok kendi
   parçalarını getirir. Kartta bir parçaya tıklayınca **Şema** sekmesi onun sayfasını
   açar.)

Boş bir sayfayla başlamak için **Yerleştir → Yeni sayfa…** komutunu
kullanın. Soldaki **Proje** ağacında bütün sayfalar listelenir. Bir sayfanın
içinde başka blokların da olması mümkündür (16 kata kadar); bir sayfa
kendini içeremez. PDF çıktısında her sayfa ayrı bir yaprak olur
(farklı değerler alan bloklar için birer yaprak daha, Alıştırma 35).

Konsoldan: `schematic.make_sheet`, `schematic.add_sheet`,
`schematic.rename_sheet`, `schematic.remove_sheet`, `schematic.list_sheets`;
öteki şema komutları `"sheet": "stage"` parametresiyle o sayfada çalışır:

```
schematic.set_value {"ref": "C1", "value": "47n", "sheet": "stage"}
```

### Alıştırma 33: Kapanmayan transistör (BSIM4 ve kaçak akım)

Kanal boyu 0,1 µm'nin altına indiğinde transistör tam kapanmaz. Kapı
gerilimi 0 V iken de akaçtan kaynağa küçük bir akım sızar; kapının altındaki
2 nm'lik oksitten bile elektron geçer (tünelleme). Telefonunuzun boştayken de
pil harcamasının bir nedeni budur. Bu etkileri **BSIM4** modeli
(`LEVEL=14` veya `LEVEL=54`) hesaplar.

**Dosya → Örnekler → Transistörler → BSIM4 model kartı: 60 nm transistörün
kaçak akımı** devresini açın. M1 ve M2 aynı `n60` kartını kullanır (yine
alıştırma için yazılmış, gerçek bir üreticinin olmayan bir kart). İkisinde
de W = 1 µm'dir; M1'in kanalı 60 nm, M2'ninki 240 nm'dir. Akaçlar 1,2 V'tadır
ve V1 kapı gerilimini 0'dan 1,2 V'a tarar.

![60 nm ve 240 nm transistörün geçiş eğrileri](../screenshots/desktop-tr-bsim4-dc.png)

**Beklenen sonuç:**

| | Kapalı (V1 = 0 V) | Açık (V1 = 1,2 V) |
|---|---|---|
| M1 (60 nm) | ≈ 1,35 nA | ≈ 639 µA |
| M2 (240 nm) | ≈ 0,46 nA | ≈ 216 µA |

Kısa kanal açıkken üç kat hızlıdır, ama kapalıyken de üç kat çok sızdırır.
1,35 nA az görünür; bir işlemcide ise milyarlarca transistör vardır. Kapalı
akımı görmek için imleci grafiğin sol ucuna götürün.

**Sorular:**

1. V2'yi 1,2 V yerine 0,05 V yapın. Kapalı akımlar ne oldu? (İkisi de
   ≈ 0,24 nA. Yüksek akaç gerilimi kısa kanalda eşiği düşürür; buna **DIBL**
   denir. Ayrıca akaç ile kapı arasındaki alan küçük bir akım daha ekler.)
2. Örneği yeniden açın, araç çubuğundaki **Sıcaklık (°C)** kutusuna 85 yazıp
   taramayı yineleyin. M1 kapalıyken ne kadar sızdırır? (≈ 8,7 nA, yaklaşık
   altı katı. Isınan çip daha çok sızdırır, sızdıran çip daha çok ısınır.)
3. Örneği yeniden açın. M1'i seçin, **Tüm model parametrelerini göster**i işaretleyin ve
   **SA** ile **SB** değerlerini `0.2u` yapın: transistörün iki yanındaki
   yalıtım artık kapıya çok yakındır ve silisyumu sıkıştırır. Akımlar ne
   oldu? (Kapalı ≈ 0,56 nA, açık ≈ 592 µA: bu kartta gerilme eşiği
   yükseltir.)

BSIM4 kartı kullanan bir transistörde boyutlara şunlar eklenir:

![BSIM4 transistörünün parametreleri](../screenshots/desktop-tr-bsim4.png)

| Alan | Anlamı |
|---|---|
| NF | Parmak sayısı: W genişliği yan yana NF parçaya bölünür |
| GEOMOD, MIN | Parmakların akaç ve kaynak bölgelerini nasıl paylaştığı |
| SA, SB, SD | Kapının yalıtıma ve komşu parmağa uzaklığı (gerilme) |
| SC (veya SCA, SCB, SCC) | Kuyu kenarına uzaklık |
| DELVTO, MULU0 | Eşik kayması ve hareketlilik çarpanı (elle ayar) |

İpuçları:

* AD, AS, PD, PS, NRD ve NRS bu kez verilmezse sıfır sayılmaz; W, NF ve
  GEOMOD'dan hesaplanır (denetçide **otomatik** yazar).
* SA, SB ve SC sıfırsa kenar uzakta sayılır, yani etkisi olmaz.
* Kartta `VERSION` yazmıyorsa 4.8 kabul edilir. 4.0'dan 4.8'e kadar olan
  sürümler okunur.
* Bazı seçenekler (`TRNQSMOD`, `ACNQSMOD`, `TNOIMOD=1`, `MTRLMOD`,
  `RGEOMOD`, `RBODYMOD=2`, `RGATEMOD=2` ve `3`) henüz desteklenmez; program bunu
  açıkça söyler.
* Gerilmenin hareketliliğe etkisi (KU0), ngspice 42'de akımı değiştirmez; CircuitCraft ise modelin
  kılavuzundaki formülü uygular. KU0 içeren kartlarda iki programın sonucu
  bu yüzden farklı olabilir.

### Alıştırma 34: Veri yolu (sekiz hat, tek çizgi)

Mikrodenetleyicili bir devrede sekiz veri hattını tek tek çizmek şemayı
okunmaz yapar. Bunun yerine hatlar kalın tek bir çizgide, bir **veri
yolunda** (bus) toplanır. Veri yolu yalnızca bir çizimdir: içindeki her hat,
adı olan sıradan bir nettir.

**1. Hazır örnek.** **Dosya → Örnekler → Mikrodenetleyiciler → Veri yolu: Arduino Uno
portunda 8 bit merdiven DAC** devresini açın. Uno'nun programı D0–D7
pinlerinde (PORTD) 0'dan 255'e kadar sayar, sonra yeniden 0'dan başlar; her
sayı 8 µs sürer. SH1 bloğunun içindeki direnç merdiveni bu sayıyı gerilime
çevirir (sayısal-analog çevirici, **DAC**): v(out) = 5 V · sayı / 256.

![Merdivenin çıkışı ve D7 hattı](../screenshots/desktop-tr-bus-scope.png)

**Beklenen sonuç** (**Osiloskop** sekmesi):

| Büyüklük | Değer | Nasıl hesaplanır? |
|---|---|---|
| Bir basamak | ≈ 19,5 mV | 5 V / 256 |
| Tepe değer | ≈ 4,98 V | 5 V · 255 / 256 |
| Periyot | 2,048 ms (≈ 488 Hz) | 256 · 8 µs |
| D7 hattı | sayı 128 olunca 5 V | en ağır bit: 128 = 2⁷ |

Grafiğin üstündeki **D[0..7]** düğmesi veri yolunun bütün hatlarını birden
gizler ya da gösterir.

**2. Veri yoluna bakın.** **Şema** sekmesine geçip kalın dikey çizgiye
tıklayın.

![Seçili veri yolu ve hatları](../screenshots/desktop-tr-bus.png)

* **Veri yolu adı** `D[0..7]` sekiz hattı anlatır: D0, D1, … D7. Panel her
  hattın bağlı olduğu pinleri listeler. Aralık yerine liste de yazılabilir:
  `SCK,MOSI,MISO`; ikisi birlikte: `A[0..3],WR`. En çok 128 hat olur.
* Hatlara giden kısa eğik çizgiler **veri yolu girişleridir**. Girişin adı,
  hangi hatta bağlandığını söyler; girişe tıklayınca **Hat** listesinden
  değiştirilebilir.
* **Bağlantıyı çizginin yeri değil, ad belirler.** Aynı adlı bir net etiketi
  de o hatta bağlıdır (bölüm 8, net etiketleri).
* Veri yolunun ucu bir bloğun veri yolu pinine tek kalın kabloyla bağlanır.
  SH1'e çift tıklayın: `B[0..7]` adlı tek bir **sayfa ucu** sekiz hattı
  birden içeri alır. Burada adlar farklıdır (D ve B); o zaman ilk hat ilk
  hatta, ikinci hat ikinciye bağlanır: D0–B0, D1–B1, … (**PgUp** ile geri
  çıkın.)

**3. Hatları ters çevirin.** Veri yolunu seçin, adını `D[7..0]` yapıp Enter'a
basın. Araç çubuğunda bitiş zamanına `100u` yazın ve **F5**'e basın.

![Ters bağlanan veri yolu: ilk on üç sayı](../screenshots/desktop-tr-bus-reversed.png)

**Beklenen sonuç:** çıkış düzgün artmaz. Artık ilk hat D7'dir ve merdivenin en
hafif girişine (B0), D0 ise en ağır girişine (B7) gider:

| Sayı | İkili (D7 … D0) | Doğru bağlantıda | Ters bağlantıda |
|---|---|---|---|
| 1 | 0000 0001 | 0,02 V | 2,5 V |
| 2 | 0000 0010 | 0,04 V | 1,25 V |
| 3 | 0000 0011 | 0,06 V | 3,75 V |

Gerçek kartlarda sık yapılan bir hatadır. Adı yeniden `D[0..7]`, bitiş
zamanını yeniden `5m` yapın.

**4. Kendiniz çizin.** Veri yolunu seçip **Delete** ile silin. Girişler yerinde
kalır, ama **F5** artık "SH1.R1.1 pininde kablo yok" der.

1. **B** tuşuna basın (ya da kütüphanede `veri yolu` arayın).
2. Önce SH1'in `B[0..7]` pinine, sonra girişlerin eğik uçlarının hizasında
   bir köşeye, sonra D0 girişinin biraz altına tıklayın.
3. **Enter**'a basın (ya da son noktaya yeniden tıklayın). **Backspace** son
   noktayı siler, **Esc** vazgeçer.

![Veri yolu çizilirken](../screenshots/desktop-tr-bus-draw.png)

4. Yeni veri yolu, bağlandığı pinin adını alır: `B[0..7]`. Girişler ise D0 …
   D7 adındadır; adı `D[0..7]` yapın. **F5**: rampa geri gelir.
5. D7'nin girişini silin. Sonra Uno'nun **D7** pinine, ardından veri yolunun
   üstüne tıklayın: yeni giriş kendiliğinden gelir ve pinin adına uyan hattı
   (D7) alır. Uyan ad yoksa en az kullanılan ilk hattı alır.

Seçili bir veri yolunun köşelerindeki kareleri sürükleyerek biçimini
değiştirebilir, çizgiye çift tıklayarak köşe ekleyip silebilirsiniz. Çizginin
kendisini sürüklerseniz girişler de birlikte gelir.

**Sorular:**

1. OUT ucundaki kaynak direnci 10 kΩ, C1 = 47 pF'tır. Çıkış yeni değerine
   yaklaşık ne kadar sürede oturur? (τ = 0,47 µs; 5τ ≈ 2,4 µs. Basamak 8 µs
   sürdüğü için yeterlidir.)
2. C1'i `1n` yaparsanız ne olur? (τ = 10 µs, bir basamaktan uzundur: basamaklar
   kaybolur, rampanın düşüşü yavaşlar. DAC'ların çıkışına bu yüzden bilerek
   bir süzgeç konur.)
3. On bitlik bir merdivende bir basamak kaç volt olur? (5 V / 1024 ≈ 4,9 mV.)

Konsoldan: `schematic.add_bus`, `schematic.shape_bus`,
`schematic.connect_bus`, `schematic.list_buses`. Örneğin sekiz pini bir
kerede bağlamak:

```
schematic.connect_bus {"bus": "BUS1", "pins": ["U1.D0", "U1.D1", "U1.D2", "U1.D3"], "lines": ["D[0..3]"]}
```

`verify.erc` çizim hatalarını da bulur: hiçbir veri yolunun üstünde olmayan
bir giriş, veri yolunda bulunmayan bir hat adı ya da birbirine değdiği hâlde
ortak hattı olmayan iki veri yolu.

### Alıştırma 35: Aynı sayfa, farklı değerler (üç bantlı süzgeç)

Alıştırma 32'de bir sayfadaki değişiklik bütün bloklara yayılıyordu. Çoğu
zaman istenen budur. Bazen de çizim aynı kalır, yalnızca birkaç değer
değişir: bir ses ekolayzerinin bantları, bir kartın birbirine benzeyen
kanalları gibi. Bunun için sayfayı kopyalamanız gerekmez, çünkü her bloğun
**kendi değerleri** olabilir.

**1. Hazır örnek.** **Dosya → Örnekler → Op-amp ve davranışsal kaynaklar →
Sayfalar: tek bant geçiren süzgeç, üç ayrı frekans** devresini açın. **Bode**
sekmesinde üç tepe görürsünüz.

![Üç bloğun Bode eğrileri](../screenshots/desktop-tr-own-bode.png)

Üç blok da `band` adlı aynı sayfayı açar. Süzgecin orta frekansı

f₀ = 1 / (2π · C · √((R1 ∥ R2) · R3)), C = C1 = C2

olduğu için yalnızca C'yi değiştirmek eğriyi biçimini bozmadan kaydırır.

**Şema** sekmesine geçip **SH1**'e tıklayın. **Özellikler** panelindeki
**Kendi değerleri** listesi bu bloğun sayfadan nerede ayrıldığını söyler:
`C1 Değer: 100n (sayfada: 10n)`. Şemada kendi değeri olan blokların sayfa adı
**altı çizili** yazılır: SH1 ve SH3 öyledir, SH2 ise tamamen sayfaya uyar.

![SH1'in kendi değerleri](../screenshots/desktop-tr-own-block.png)

**2. Yalnız bir blok.** SH2'ye çift tıklayın ve **C1**'i seçin. Panelin en
üstünde **Değişiklik** satırı vardır:

* **Her yerde**: sayfanın kendisi değişir, bütün bloklar buna uyar.
* **Yalnız SH2**: parça bu değeri yalnızca bu bloğun içinde alır.

**Yalnız SH2**'yi seçin ve değeri `4.7n` yapın. Ardından **C2**'yi seçip onu
da `4.7n` yapın; seçiminiz sayfadan çıkana kadar geçerli kalır. Şemada iki
değer de altı çizili olur, panel sayfadaki değeri de gösterir.

![SH2'nin içinde: yalnız burada değişen C1 ve C2](../screenshots/desktop-tr-own-sheet.png)

**AC taraması** düğmesine basın.

**3. Her yerde.** **Şema** sekmesine dönüp **R2**'yi seçin, bu kez **Her
yerde**'ye basın ve değeri `1.2k` yapın. **AC taraması**na yeniden basın.

**4. Sayfaya dönüş.** **PgUp** ile çıkın, SH2'yi seçin ve **Kendi değerleri**
listesinde C1 ile C2'nin yanındaki **×** düğmelerine basın. SH2 yeniden
sayfadaki 10 nF'ı kullanır. (Aynı işi sayfanın içindeki **Sayfadaki değerlere
dön** düğmesi de yapar.) Bir kez daha **AC taraması**.

**Beklenen sonuç** (tepe frekansları; tepeler hep ≈ +0,5 dB):

| | v(low): SH1 | v(mid): SH2 | v(high): SH3 |
|---|---|---|---|
| Örneğin ilk hâli | ≈ 99,6 Hz | ≈ 996 Hz | ≈ 9,96 kHz |
| SH2'de C1 = C2 = 4,7 nF | ≈ 99,6 Hz | ≈ 2,12 kHz | ≈ 9,96 kHz |
| Sayfada R2 = 1,2 kΩ | ≈ 147 Hz | ≈ 3,13 kHz | ≈ 14,7 kHz |
| SH2 sayfaya dönünce | ≈ 147 Hz | ≈ 1,47 kHz | ≈ 14,7 kHz |

Kendi değeri olan C1 ve C2 sayfadaki değişikliklerden etkilenmez, ama aynı
blokların R2'si sayfaya uymayı sürdürür: blok yalnızca **farklı olanı** saklar.

Değerden başka kaynağın dalga biçimi, bütün parametreler (tolerans, sıcaklık
katsayısı, anahtarın konumu…), ayak izi ve Arduino Uno'nun programı da bir
blokta farklı olabilir. Canlı simülasyonda tıkladığınız bir anahtar yalnızca o
blokta konum değiştirir. Çizim, kablolar ve net adları ise her yerde aynıdır.
Simülasyon, malzeme listesi, kart, Monte Carlo ve SPICE çıktısı her bloğu
kendi değerleriyle görür; PDF çıktısı farklı değerli bloklar için ayrı bir
yaprak ekler.

**Sorular:**

1. Orta frekansı R3 ile de kaydırabilirdik. Neden C seçildi? (Tepenin
   kazancı R3 / (2 · R1), keskinliği Q = π · f₀ · C · R3'tür; C değişince
   f₀ · C sabit kaldığı için ikisi de aynı kalır.)
2. SH1'i kopyalayıp yapıştırırsanız yeni bloğun C1'i kaç nF olur? (100 nF:
   kopya, bloğun kendi değerlerini de alır.)
3. SH1'in yarısı kadar frekansta dördüncü bir bant ekleyin: sayfa
   kütüphanesinden yeni bir `band` bloğu koyun ve panelindeki **Kendi
   değerleri** satırından C1 ile C2'ye `200n` verin.

Konsoldan: bir parçanın **yolu** (`SH2.C1`) yalnız o yeri, `"sheet"` ile
yazılan düz adı bütün yerleri değiştirir:

```
schematic.set_value {"ref": "SH2.C1", "value": "4.7n"}
schematic.set_value {"ref": "R2", "value": "1.2k", "sheet": "band"}
schematic.list_own_values {}
schematic.clear_own_values {"ref": "SH2"}
```

### Alıştırma 36: Netlist'e bakmak (sayfalar ve alt devreler)

Simülatör şemayı değil, onun **netlist**'ini hesaplar: hangi parçanın hangi
düğümler arasında durduğunu yazan bir metin. Aynı metni ngspice gibi başka
SPICE programları da okur. Bu alıştırmada üç bantlı süzgecin netlist'inde,
çizimde yaptığınız her değişikliğin nereye yazıldığını izleyeceksiniz.

**1. Pencereyi açın.** **Dosya → Örnekler → Op-amp ve davranışsal kaynaklar →
Sayfalar: tek bant geçiren süzgeç, üç ayrı frekans** devresini açın, sonra
**Dosya → SPICE netlist…** penceresine bakın.

![Üç bantlı süzgecin netlist'i](../screenshots/desktop-tr-netlist.png)

* `rl1 low 0 1e4`: RL1, `low` netiyle toprak (`0`) arasında 10 kΩ. Kartın ilk
  harfi parçanın türünü söyler: `r` direnç, `c` kondansatör, `v` gerilim
  kaynağı, `e` gerilim kontrollü kaynak (ideal op-amp böyle yazılır).
* `.subckt band in out …` ile `.ends band` arası **sayfanın kendisidir**. Üç
  blok olsa da bir kez yazılır; `in` ile `out` sayfanın portlarıdır.
* `xsh2 in mid band` bir **bloktur**: SH2, `band` sayfasını `in` ve `mid`
  netlerine bağlar.
* `params: c1=1e-8 c2=1e-8` sayfadaki değerlerdir (10 nF). SH1 kendi
  değerini kartında söyler: `c1=1e-7` (100 nF). SH2 bir şey söylemez, çünkü
  sayfaya uyar.

**2. Açılmış hâli.** Pencerenin üstünde **Açılmış**'ı seçin. Şimdi her bloğun
her parçası tek tek yazılır (`rsh1.r1`, `rsh2.r1`, `rsh3.r1`). Devre aynıdır,
ama parça ve blok kartları 13'ten 22'ye çıkar ve üç bloğun aynı çizim olduğu
artık görünmez. **Alt devre olarak** seçeneğine dönün.

**3. Değiştirin ve izleyin.** Pencereyi başlığından tutup kenara çekin. Açık
kalabilir: metin her değişiklikten sonra kendiliğinden yenilenir.

| Şemada | Netlist'te değişen satırlar |
|---|---|
| SH2'nin içinde C1 ve C2, **Yalnız SH2**, `4.7n` | `xsh2 in mid band c1=4.7e-9 c2=4.7e-9` |
| Sayfada R2, **Her yerde**, `1.2k` | `r2 n1 0 1.2e3` (yalnız bu satır) |
| SH1'in içinde R2, **Yalnız SH1**, `2.7k` | `xsh1 …` kartına `r2=2.7e3`, `params:` listesine `r2=1.2e3` eklenir; `r2` kartı `{r2}` olur |

Bir değer ancak bloklar arasında **farklılaşınca** parametre olur. Çizimin bir
kez yapılıp çok kez kullanılması netlist'te de aynen görünür.

**4. Başka bir programda.** **.cir olarak kaydet…** ile `suzgec.cir` adıyla
kaydedin. Bilgisayarınızda ngspice varsa dosyanın sonundaki `.end` satırının
üstüne şunları ekleyip `ngspice suzgec.cir` ile çalıştırın:

```
.control
ac dec 50 10 100k
plot vdb(low) vdb(mid) vdb(high)
.endc
```

**Beklenen sonuç:** iki programda da tepeler ≈ 99,6 Hz (SH1), ≈ 3,13 kHz (SH2)
ve ≈ 14,7 kHz (SH3) frekanslarındadır.

`suzgec.cir` dosyasını CircuitCraft'ta **Aç…** ile de açabilirsiniz. Sonuçlar
aynı çıkar, ama çizim geri gelmez: netlist parçaların yerini bilmez, her
`.subckt` de sayfa olarak değil SPICE alt devresi olarak açılır (Alıştırma 13).
Çiziminizi saklamak için dosyayı her zaman `.json` olarak da kaydedin.

**Sorular:**

1. SH3'teki C1'i de sayfadaki değere (10 nF) döndürürseniz `xsh3` kartından ne
   silinir? (`c1=1e-9`. Söylenmeyen değer sayfanınkidir.)
2. `band` sayfasına bir direnç daha çizerseniz iki yazımda kaçar satır
   eklenir? (Alt devre olarak 1, açılmış 3.)
3. Sayfada bir gerilim kaynağı olsaydı ve yalnız SH2'de sinüs üretseydi ne
   olurdu? (Dalga biçimi tek bir sayı değildir, parametre olamaz. O blok için
   `band_2` adlı ikinci bir `.subckt` yazılırdı.)

Konsoldan: `document.export_spice {}` alt devrelerle,
`document.export_spice {"flat": true}` açılmış olarak verir; `"path":
"suzgec.cir"` eklerseniz dosyaya da yazar.

### Alıştırma 41: Geçiş distorsiyonu (harmonikler ve THD)

Bir yükselteç sinyalin biçimini bozarsa çıkışta girişte olmayan frekanslar
belirir. 1 kHz'lik bir sinüsün bozulmuş hâli 1 kHz'lik **temel bileşen** ile
2, 3, 4 … kHz'teki **harmoniklerin** toplamıdır. Bozulmanın tek sayıyla ölçüsü
**toplam harmonik distorsiyondur** (THD): harmoniklerin kareleri toplanır,
karekökü alınır ve temel bileşene bölünür.

**Dosya → Örnekler → Transistörler → Geçiş distorsiyonu: B ve AB sınıfı çıkış
katı (distorsiyon analizi)** devresini açın. Aynı sinüs (2 V, 1 kHz) iki çıkış
katını sürer:

* **B sınıfı** (Q1, Q2, çıkışı `b`): giriş doğrudan bazlara gider. Giriş
  yaklaşık ±0,6 V'un içindeyken iki transistör de kapalıdır.
* **AB sınıfı** (Q3, Q4, çıkışı `ab`): D1 ve D2 bazların arasında iki diyot
  gerilimi tutar, transistörler sıfır geçişinde de biraz iletir.

**Distorsiyon** sekmesi kendiliğinden açılır.

![Harmonikler ve dalga biçimleri](../screenshots/desktop-tr-distortion.png)

Alttaki grafik incelenen periyottur: `b` sıfır geçişlerinde düz kalır, buna
**geçiş distorsiyonu** denir. Üstteki çubuklar harmoniklerdir. **Temel
bileşene göre dB** seçiliyken 1 kHz çubuğu 0 dB'dir ve her −20 dB on kat
küçük demektir.

**Beklenen sonuç:**

| | v(b), B sınıfı | v(ab), AB sınıfı |
|---|---|---|
| Temel bileşen (1 kHz) | 1,111 V | 1,922 V |
| 3. harmonik (3 kHz) | 225 mV | 5,78 mV |
| THD | %22,0 | %0,313 |

**Genlik değişince:** **Simülasyon → Parametre taraması…** penceresinde
**Değişen parça** olarak **V1: Genlik**, **Değerler** için `0.5 1 2 5 10`,
**Analiz** için **Değere göre distorsiyon (THD)** ve **Sinyal** için `v(b)`
seçip **Taramayı çalıştır**'a basın. Sonra aynı taramayı `v(ab)` için yapın.

![Genliğe göre THD](../screenshots/desktop-tr-distortion-sweep.png)

| V1 genliği | THD, v(b) | THD, v(ab) |
|---|---|---|
| 0,5 V | %101 | %0,0985 |
| 1 V | %49,1 | %0,219 |
| 2 V | %22,0 | %0,313 |
| 5 V | %8,56 | %0,276 |
| 10 V | %4,21 | %9,52 |

**Sorular:**

1. B sınıfında THD neden sinyal küçüldükçe büyür? (Düz kalan bölge hep
   aynı genişliktedir, yaklaşık ±0,6 V. Küçük sinyalin daha büyük bölümü
   onun içinde kalır. Bu yüzden böyle bir yükselteç kısık seste daha kötü
   duyulur.)
2. AB sınıfı 10 V'ta neden birden bozulur? (Giriş 10 V iken R1'in üstünde
   2 V'tan az kalır; R1 artık Q3'ün bazını besleyemez ve tepeler kesilir. Bu
   geçiş distorsiyonu değil, **kırpılmadır**. **Distorsiyon** sekmesindeki
   dalga biçiminde görebilirsiniz.)
3. V1'i yeniden 2 V yapın. R1 ve R2'yi `47k`, sonra `1k` yapıp **Simülasyon →
   Distorsiyon analizi…** ile tekrarlayın. `v(ab)` nasıl değişir? (47 kΩ ile
   %1,55; 1 kΩ ile %0,0111. Bedeli boşta akan akımdır: 1 kΩ ile diyotlardan
   yaklaşık 10 mA akar ve transistörler sinyal yokken de ısınır.)
4. Çift harmonikler (2, 4, 6 kHz) neden yok denecek kadar küçüktür? (Devrenin
   üst ve alt yarısı aynıdır. Artı ve eksi yarım dalga aynı biçimde
   bozulunca yalnız tek harmonikler oluşur.)

İpuçları:

* Program devreyi, dalga biçimi her periyotta kendini tekrarlayana kadar
  çalıştırır ve son periyodu inceler. **En çok (periyot)** sınırına
  ulaşılırsa sekmede bir uyarı çıkar.
* **Temel frekans** 0 ise sinüs ve darbe kaynaklarından alınır. Kaynakların
  frekansları farklıysa kendiniz yazın.
* THD yalnız istediğiniz harmonikleri sayar (**En yüksek harmonik**,
  başlangıçta 9). Keskin köşeli dalgalarda daha yüksek bir sayı seçin.
* SPICE dosyasındaki `.four 1k v(b) v(ab)` kartı, bir `.tran` kartıyla birlikte
  okunur ve distorsiyon analizi olarak önerilir. SPICE'ta olduğu gibi `.tran`
  süresinin son periyodu incelenir.

Konsoldan aynı işler:

```
sim.run_fourier {"signals": ["v(b)", "v(ab)"]}
sim.step {"ref": "V1", "param": "amplitude", "values": [0.5, 1, 2, 5, 10], "analysis": "sim.run_fourier", "signals": ["v(b)"]}
```

### Alıştırma 42: Veri sayfasına göre ölçmek (ölçüm betiği)

Bir süzgeç "iyi görünüyor" diye teslim edilmez. Veri sayfasında aşımın,
yükselme süresinin, köşe frekansının sınırları yazar ve her değişiklikten
sonra hepsi yeniden ölçülür. **Ölçüm betiği** bunu tek düğmeye indirir:
hangi analizlerin yapılacağını, eğrilerden hangi sayıların okunacağını ve
kabul sınırlarını yazarsınız, program hepsini ölçüp karşılaştırır.

**Dosya → Örnekler → Op-amp ve davranışsal kaynaklar → Ölçümler: veri
sayfasına göre sınanan süzgeç (ölçüm betiği)** devresini açın. Bu, Alıştırma
29'daki Sallen-Key süzgecidir. **Ölçümler** sekmesi kendiliğinden açılır.

![Ölçüm betiği, sonuçlar ve ölçülen noktalar](../screenshots/desktop-tr-measure.png)

Solda betik, sağda sonuç tablosu, altında seçili ölçümün okunduğu eğri var.
Tablodaki bir ada tıklayınca betikteki satırı ve eğrideki noktaları
işaretlenir.

**Beklenen sonuç:**

| Ölçüm | Anlamı | Değer | Sınır | |
|---|---|---|---|---|
| `final` | son değer | 1 V | 0,99 … 1,01 V | tutuyor |
| `top` | en büyük değer | 1,057 V | yok | |
| `overshoot` | aşım (%) | 5,69 | en çok 5 | **tutmuyor** |
| `rise` | yükselme süresi, %10 – %90 | 304,1 µs | en çok 400 µs | tutuyor |
| `settling` | son değerin %1 yakınına yerleşme | 967,2 µs | en çok 1 ms | tutuyor |
| `gain` | 20 Hz'te kazanç | 0 dB'ye çok yakın | ±0,1 dB | tutuyor |
| `corner` | köşe frekansı (−3 dB) | 1,122 kHz | 1 … 1,2 kHz | tutuyor |
| `stopband` | 10 kHz'te zayıflatma | −38,77 dB | en çok −35 dB | tutuyor |

**Betik nasıl okunur?**

```
.tran 2u 5m
.meas tran top MAX v(out)
.meas tran overshoot PARAM='100*(top-final)/final'
+ HIGH=5
```

* `.tran 2u 5m` 5 ms'lik geçici durum analizi yapar. `.ac`, `.dc`, `.op`,
  `.noise` ve `.four` da yazılabilir; betikte birkaç analiz olabilir.
* `.meas tran top MAX v(out)`: geçici durum sonucunda `v(out)`'un en büyük
  değerini ölç, adına `top` de.
* `PARAM='…'` daha önce ölçülen sonuçlarla hesap yapar.
* `LOW=` ve `HIGH=` kabul sınırlarıdır. Sınırı olmayan ölçüm yalnız
  gösterilir.
* `+` ile başlayan satır bir öncekinin devamıdır, `*` ile başlayan satır
  açıklamadır.

Ezberlemeniz gerekmez: **Ölçüm ekle** menüsü yükselme süresi, gecikme, aşım,
yerleşme, ortalama ve etkin değer, frekans, güç, köşe frekansı, faz payı,
gürültü ve distorsiyon ölçümlerini hazır yazar. Betik tasarımla birlikte
kaydedilir.

**Sorular:**

1. Aşımı sınırın içine alın. **Şema** sekmesinde C1'i `20n` yapın, **Ölçümler**
   sekmesinde **Betiği çalıştır**'a basın. (Aşım %4,33'e iner, köşe frekansı
   1,125 kHz olur, bütün ölçümler tutar. Süzgecin Q değeri √(C1/C2)/2'dir:
   0,74'ten 0,71'e, yani Butterworth süzgecine geldiniz.)
2. Aşım C1'e nasıl bağlı? **Simülasyon → Parametre taraması…** penceresinde
   **C1**, değerler `15n 18n 20n 22n 27n`, analiz **Değere göre ölçüm
   betiğinin bir sonucu**, ölçüm `overshoot`. (%1,18; 2,99; 4,33; 5,69; 9,00.)
3. Bir devre sınırları tuttu, peki üretilen 200 tanesinden kaçı tutar?
   C1 `20n` iken **Simülasyon → Monte Carlo (toleranslar)…** penceresinde
   **Ölçüm betiği**'ni ve `overshoot`'u seçip çalıştırın. (Aşım devrelerin
   %82,5'inde sınırın içindedir; bütün sınırları birlikte tutanlar %82'dir.
   Yani beş süzgeçten biri kapıdan döner. Örneğin ilk hâlinde, C1 `22n` iken
   bu sayı yalnızca %16'dır.)

   ![Ölçüm betiğiyle Monte Carlo: aşımın dağılımı ve verim](../screenshots/desktop-tr-measure-yield.png)

4. Verimi %95'in üstüne çıkarın, ama toleransları değiştirmeden. (C1'i `18n`
   yapın: aşım bütün devrelerde tutar, bütün sınırlar birlikte %98. Sınırın
   tam kenarında değil, ortasında tasarlamak daha pahalı parçadan ucuzdur.
   `16n` fazla gelir: bu kez yerleşme süresi bazı devrelerde 1 ms'yi aşar ve
   verim %93'e düşer.)

İpuçları:

* Betikte hata varsa satır kırmızı olur ve nedeni altta yazar. Hatalı betik
  tasarımla birlikte saklanmaz; önce düzeltin.
* **Tabloyu kopyala** sonuçları bir hesap tablosuna yapıştırılacak biçimde
  panoya koyar.
* `.meas` satırları olan bir SPICE dosyası açılınca betik kendiliğinden
  oluşur.

Konsoldan aynı işler:

```
sim.measure {}
sim.measure {"script": ".tran 2u 5m\n.meas tran top MAX v(out) HIGH=1.05"}
sim.step {"ref": "C1", "values": [15e-9, 18e-9, 20e-9, 22e-9, 27e-9], "analysis": "sim.measure", "signals": ["overshoot"]}
```

Komut satırından `circuitcraft-cli measure --doc devre.json` bir sınır
tutmazsa hata koduyla biter; böylece her değişiklikten sonra kendiliğinden
çalıştırılabilir.

### Alıştırma 43: Uzun simülasyonlar (ilerleme ve durdurma)

Uzun bir hesap sürerken pencere çalışmaya devam eder: şemada gezebilir,
eski grafiklere bakabilir, hesabı durdurabilirsiniz.

1. **Dosya → Örnekler → Transistörler → Ortak emetörlü yükselteç** devresini
   açın. Araç çubuğunda **Bitiş zamanı** kutusuna `10` yazıp Enter'a basın ve
   F5 ile geçici durum analizini başlatın. Kaynak 1 kHz olduğu için bu 10 000
   periyot demektir.
2. Altta açılan küçük pencerede hesabın yüzde kaçının bittiği, geçen süre ve
   yaklaşık kalan süre yazar. Bu sırada **Şema** sekmesine geçin, tekerlekle
   yakınlaştırın.

   ![Hesap sürerken şema kullanılabilir](../screenshots/desktop-tr-run-progress.png)

3. **Durdur** düğmesine (ya da Shift+F5'e) basın. Osiloskopta ne görüyorsunuz?
   (Bir önceki analizin eğrisini: durdurulan hesap sonuç bırakmaz.)
4. Hesabı yeniden başlatın ve bitmeden `RC` direncinin değerini değiştirin.
   Çıktı panelinde ne yazar, neden? (Hesap eski devre içindi; sonucu yeni
   şemayla karıştırılmasın diye durdurulur.)
5. Bitiş zamanını `2` yapıp hesabın bitmesini bekleyin. `v(c)` neden düz bir
   şerit gibi görünür? (2000 periyot birkaç yüz piksele sığar. Şeridin alt ve
   üst kenarı gerçek tepe değerleridir: 4,6 V ile 6,4 V arası.)

İpuçları:

* Aynı anda tek hesap yürür. Yeni bir analiz başlatmak öncekini durdurur;
  aynı analizi bir daha başlatmak ise süren hesabı bozmaz.
* Kart üzerinde parça taşımak hesabı durdurmaz, çünkü devre değişmez.
* Distorsiyon analizinde yüzde görünmez: devrenin kaç periyotta oturacağı
  önceden bilinemez. Geçen süre ve **Durdur** yine vardır.
* Canlı simülasyonda çok hızlı bir devre (örneğin MHz'lik bir kaynak) gerçek
  zamana yetişemez. Pencere donmaz; durum çubuğu simülasyonun seçilen hızın
  yüzde kaçıyla ilerlediğini söyler. Hızı 1:100 ya da 1:1000 yapın.

### Alıştırma 44: Hata mesajlarını okumak

Bir şey çalışmadığında ilk bakılacak yer **Çıktı** panelidir. Arayüz
Türkçeyse hatanın nedeni de Türkçe yazar.

1. **Dosya → Örnekler → Temel devreler** altından **RC alçak geçiren
   süzgeç** devresini açın. Kütüphaneden bir direnç alıp boş bir yere bırakın, hiçbir
   yere bağlamayın ve F5'e basın. Kırmızı satır ne diyor?
   (`hata  sim.run_tran [geçersiz parametre]: R2.1 pini bağlı değil`)

   ![Hata nedeni ve ipucu Türkçe](../screenshots/desktop-tr-errors.png)

2. Satırı parça parça okuyun: önce çalışmayan komut (`sim.run_tran`), köşeli
   ayraçta hatanın türü, iki noktadan sonra nedeni. Altındaki sarı **İpucu**
   ne yapabileceğinizi söyler. Direnci silin, F5 yeniden çalışır.
3. **Simülasyon → Ölçümler…** ile açılan sekmede betiğe şu üç satırı yazın:

   ```
   .tran 10u 5m
   .meas tran vmax max v(out)
   .meas tran t find q(out)
   ```

   Hangi satır kırmızı, neden? (`3. satır: henüz desteklenmiyor: q() işlevi`.
   `q` yerine `v` ve sonuna `at=1m` yazınca düzelir.)
4. **Görünüm → Dil** menüsünden English'i seçin. Betiğin altındaki açıklama
   nasıl değişti? (`Line 3: not yet supported: function q()`)

İpuçları:

* Mesajdaki parça, düğüm ve dosya adları çevrilmez; onları şemada aynen
  arayabilirsiniz.
* İnternette ararken İngilizce karşılığı işe yarar: dili değiştirip işlemi
  yineleyin.
* `circuitcraft-cli` ve yapay zekâ ajanları (MCP) hataları her zaman İngilizce
  alır; böylece yazdığınız betikler dil ayarından etkilenmez.

## 8. Fareyle devre kurmak

### Parça kütüphanesi ve yerleştirme

Profesyonel şema programlarında olduğu gibi parçalar önce kütüphaneden
alınır, sonra şemada istenen yere bırakılır.

![Parça kütüphanesi ve yerleştirme](../screenshots/desktop-tr-library-placing.png)

1. Soldaki **Parça kütüphanesi** parçaları gruplar halinde gösterir: pasif
   elemanlar, kaynaklar, yarı iletkenler, analog entegreler, bağımlı
   kaynaklar, toprak. Bir parçaya bir kez tıklayınca altında sembolü
   görünür.
2. Parçayı almak için üzerine **çift tıklayın** ya da **Yerleştir**
   düğmesine basın. Araç çubuğundaki hızlı düğmeler ve **Yerleştir** menüsü
   de aynı işi yapar.
3. Parçanın soluk bir kopyası fareyle birlikte gezer ve ızgaraya oturur.
   Şemada **tıkladığınız yere** yerleşir. Araç açık kalır: tekrar
   tıklayarak aynı parçadan bir tane daha koyabilirsiniz.
4. Yerleştirmeden önce **R** tuşu parçayı 90° döndürür.
5. **Esc** tuşu ya da **sağ tık** yerleştirmeyi bitirir.

Klavyeyle daha hızlı: fare şemanın üzerindeyken **P** tuşuna basın, arama
kutusuna parçanın adını yazın (ör. `kond`, `sinüs`, `led`, `op`). **↑ / ↓**
ile listede gezinin, **Enter** ile parçayı alın. Arama Türkçe adlarla
olduğu kadar İngilizce adlarla da (`resistor`, `pulse`) çalışır.

Her yerleştirme tek bir `schematic.add_component` komutudur (konum ve
dönüş açısıyla birlikte); **Geri al** bir tıkla geri alır.

### Diğer fare işlemleri

![Şema düzenleyici](../screenshots/desktop-tr-editor.png)

| Ne yapmak istiyorsunuz? | Nasıl? |
|---|---|
| Parça eklemek | Parça kütüphanesinden parçayı alın, şemada istediğiniz yere tıklayın (yukarıya bakın) |
| Parçayı taşımak | Parçanın gövdesini sürükleyin (ızgaraya oturur) |
| Parçayı döndürmek | Parçaya tıklayıp **R** tuşuna basın (ya da paneldeki **Döndür**); her basışta 90° döner. Birden çok parça seçiliyse hepsi birlikte döner |
| Yakınlaştırmak / kaydırmak | Fare tekerleği yakınlaştırır; sağ (veya orta) tuşla sürükleyince şema kayar; **Parçaları sığdır** (Home) tüm devreyi, **Sayfayı sığdır** bütün sayfayı gösterir |
| Kablo çekmek | Bir pinin üzerine gelin (mavi halka ve pin adı görünür), basılı tutup başka bir pine sürükleyin; ya da pine tıklayın, köşe istediğiniz yerlere tıklayın ve öbür pine tıklayın (aşağıya bakın) |
| Veri yolu çizmek | **B**'ye basın, noktalarına tıklayın, **Enter** ile bitirin; bir pini hatta bağlamak için pinden veri yoluna kablo çekin (Alıştırma 34) |
| Birden çok parça seçmek | Boş bir yerden kutu çizin (sağa doğru: tamamen içindekiler, sola doğru: kutunun değdiği her parça); **Shift**+tık bir parçayı ekler ya da çıkarır; **Ctrl+A** hepsini seçer |
| Kopyalamak / yapıştırmak | **Ctrl+C** / **Ctrl+X** / **Ctrl+V** (yapıştırılan parçalar farenin olduğu yere gelir); **Ctrl+D** seçimi hemen altına çoğaltır; **Düzen** menüsünde de var |
| Değer değiştirmek | Parçaya tıklayın, **Özellikler** panelinde `4.7k`, `100n`, `1m` gibi yazın |
| Bir değeri yalnız bir blokta değiştirmek | Bloğu çift tıklayarak açın, parçaya tıklayın, **Değişiklik** satırında **Yalnız SH2** seçin, değeri yazın (Alıştırma 35) |
| Kaynağı sinüs/darbe yapmak | Kaynağa tıklayın, **Dalga biçimi** kutusundan **Sinüs** ya da **Darbe** seçin |
| Silmek | Parçaya ya da kabloya tıklayıp (ya da birkaç parça seçip) **Delete** tuşuna basın (veya paneldeki **Sil** düğmesi) |
| Geri almak | **Geri al** (↶) düğmesi ya da Ctrl+Z (Yinele: Ctrl+Y); her işlem geri alınabilir |
| Kaydetmek / açmak | **Dosya → Aç…** (Ctrl+O) ve **Farklı kaydet…** (Ctrl+Shift+S) işletim sisteminin dosya penceresini açar. **Kaydet** (Ctrl+S) açılan ya da kaydedilen dosyanın üzerine yazar; yeni bir devrede önce dosya adını sorar. Dosya yolunu elle yazmak için **Dosya → Yol ya da bağlantı aç…** |

**Alıştırma:** **Yeni** ile boş bir sayfa açın ve fareyle bir gerilim bölücü
kurun: gerilim kaynağı (5 V), 4,7 kΩ ve 10 kΩ iki direnç, bir toprak. Kaynağın
+ ucunu (pin 1) R1'e, R1'i R2'ye, R2'yi ve kaynağın − ucunu toprağa bağlayın.
**Çalışma noktası** (Ⓥ) düğmesine basın: düğüm gerilimleri şemada sarı
kutucuklarla gösterilir. Orta noktada yaklaşık **3,40 V** görmelisiniz.

Her fare işlemi arka planda bir komut çalıştırır (`schematic.move_component`,
`schematic.connect` ...); alttaki **Çıktı** panelinde hangi komutun çalıştığını
görebilirsiniz.

### Seçmek, kopyalamak ve köşeli kablolar

Aynı katı ikinci kez kurmak yerine kopyalayabilirsiniz. Bu alıştırmada
açılıştaki RC süzgecinden **iki katlı** bir süzgeç yapacağız.

1. Şemada **C1**'in sağındaki boş bir yere basın ve fareyi basılı tutarak
   sola, **R1**'in üstüne doğru çekin. Sola doğru çizilen kutu kesik
   çizgilidir ve **değdiği** her parçayı seçer (sağa doğru çizilen düz
   çizgili kutu yalnızca **tamamen içinde** kalanları seçer). R1 ve C1
   mavi olur; **Özellikler** panelinde "2 parça seçili" yazar.

   ![Kutu ile seçim](../screenshots/desktop-tr-select.png)

2. **Ctrl+C** ile kopyalayın. Fareyi C1'in sağındaki boş bir yere götürüp
   **Ctrl+V**'ye basın. Kopyalar **R2** ve **C2** adını alır; aralarındaki
   kablo da gelir. Yeni parçalar seçili kalır: birini sürükleyince ikisi
   birlikte taşınır. R2'yi R1 ile aynı hizaya getirin.
3. **Köşeli kablo:** C1'in üst pinine **tıklayın** (basılı tutmayın).
   Kablo fareyi izler. R2'nin hemen solunda, R2'nin üst pini hizasında bir
   noktaya tıklayın: orada bir köşe oluşur. Sonra R2'nin üst pinine
   tıklayın. **Backspace** son köşeyi geri alır, **Esc** vazgeçer.
4. C2'nin alt pinine tıklayıp C1'in alt pinine tıklayın (toprak).
5. R2 ile C2 arasındaki kabloya tıklayın, **Düğüm adı** kutusuna `out2`
   yazıp Enter'a basın. (Kopyalanan kablonun `out` adı yapıştırırken
   bırakılır; yoksa iki düğüm aynı adla kısa devre olurdu.)

![İki katlı RC süzgeç; köşeli kablo seçili](../screenshots/desktop-tr-two-stage.png)

Seçili bir kablonun köşeleri küçük karelerle görünür. Bir kareyi
sürükleyerek köşeyi taşıyabilir, kablonun bir parçasını sürükleyerek yeni
köşe ekleyebilir, kareye çift tıklayarak köşeyi silebilirsiniz.
**Köşeleri kaldır** düğmesi kabloyu yeniden otomatik L biçimine döndürür.
Köşeler yalnızca çizimi değiştirir; devre (netlist) aynı kalır.

Şimdi **AC taraması** düğmesine basın ve **Bode** sekmesine bakın.

![İki katlı süzgecin Bode grafiği](../screenshots/desktop-tr-two-stage-bode.png)

**Beklenen sonuç** (imleç 1 kHz'te):

| Düğüm | Tek kat (Alıştırma 2) | İki katlı devrede |
|---|---|---|
| v(out) | −16,1 dB | ≈ −16,57 dB |
| v(out2) | – | ≈ −32,64 dB |

v(out2)'nin −3 dB frekansı yaklaşık **59,6 Hz**'dir (tek katta 159 Hz).
Eğim de iki katına çıkar: yüksek frekanslarda frekans 10 kat artınca
genlik 40 dB düşer (ikinci dereceden süzgeç).

**Sorular:**

1. Neden −3 dB frekansı 159 Hz / 2 değil de 59,6 Hz? (İkinci kat
   birincinin yükü olur. Aktarım işlevi 1 / (1 + 3sRC + (sRC)²), yani
   x = ωRC için (1 − x²)² + 9x² = 2.)
2. v(out) neden tek kat devresindekinden biraz daha düşük? (C1'e paralel
   olarak R2 + C2 kolu bağlıdır.)
3. İki kat arasına bir gerilim izleyici (op-amp) koyarsanız ne değişir?

Bu işlemlerin her biri bir komuttur (`schematic.copy`, `schematic.paste`,
`schematic.move_components`, `schematic.connect` ile `corners`,
`schematic.set_wire_corners`); hepsi **Geri al** ile geri alınır.

### Güç sembolleri ve net etiketleri

Büyük şemalarda besleme kablolarını her parçaya çekmek çizimi kalabalık
yapar. Profesyonel şema programlarında olduğu gibi bir neti **adıyla**
bağlayabilirsiniz:

* **Güç sembolü** (VCC, +5V, +3V3, +12V, −12V): tek uçlu bir semboldür,
  üzerindeki ad netin adıdır. Aynı adlı bütün güç sembolleri kablo
  çekmeden aynı nettir. Adı `-` ile başlayanlar (ör. −12V) aşağı bakar.
* **Net etiketi**: bir kabloya ya da pine bağlanan bayrak biçiminde tek
  uçlu bir semboldür. Aynı adlı etiketler (ve güç sembolleri) birbirine
  bağlıdır.
* Her ikisi de parça kütüphanesinde **Toprak, güç ve net etiketleri**
  altındadır (arama kutusuna `güç`, `vcc` ya da `etiket` yazabilirsiniz).
  Yeni bir etiket boş bir adla (`NET1`, `NET2` …) gelir; seçip
  **Özellikler** panelindeki **Net adı** kutusuna istediğiniz adı yazın.
* Adlarda harf, rakam, `_`, `+` ve `-` kullanılabilir. Büyük/küçük harf
  fark etmez (`+5V` ile `+5v` aynı nettir, SPICE'ta olduğu gibi). `GND`
  ya da `0` adı toprak demektir.
* Bir kablonun **Düğüm adı** kutusuna başka bir netin adını yazarsanız iki
  net birleşir; etiketlerde olduğu gibi.
* **Önemli:** güç sembolü yalnızca netine ad verir, gerilim **vermez**.
  O neti bir kaynak (ör. V1) beslemelidir. Yalnızca bir etikete ya da güç
  sembolüne bağlı kalan bir pin "bağlı değil" sayılır; simülasyon hangi pin
  olduğunu söyler.

![Kütüphanede "etiket" araması ve net etiketi yerleştirme](../screenshots/desktop-tr-netlabel.png)

**Alıştırma:** **Dosya → Örnekler → Ayrık ±12 V besleme** devresini açın.
Solda iki 12 V'luk kaynak seri bağlıdır; ortaları topraktır. V1'in üstü
**+12V**, V2'nin altı **−12V** güç sembolüne gider. Ortadaki R1 = 10 kΩ ve
R2 = 20 kΩ bölücü kendi güç sembolleriyle beslenir: kaynaklara hiçbir kablo
çekilmemiştir. Bölücünün ortası **OUT** etiketiyle sağdaki yük direncine
(RL = 10 kΩ) gider; arada kablo yoktur. Örnek açılınca çalışma noktası
hesaplanır. OUT etiketlerinden birine tıklayın: **Net adı** kutusunda
`OUT` yazar.

![Güç sembolleri, net etiketleri ve çalışma noktası](../screenshots/desktop-tr-power-labels.png)

**Beklenen sonuç:**

| Büyüklük | Değer | Nasıl hesaplanır? |
|---|---|---|
| v(+12V), v(−12V) | +12 V, −12 V | Kaynaklar |
| v(out) | **2,4 V** | Thevenin: 4 V ve 10 kΩ ∥ 20 kΩ = 6,67 kΩ; RL ile 4 V · 10 / 16,67 |
| i(r1) | 0,96 mA | (12 − 2,4) V / 10 kΩ |
| i(r2) | 0,72 mA | (2,4 + 12) V / 20 kΩ |
| i(rl) | 0,24 mA | 2,4 V / 10 kΩ = 0,96 − 0,72 |
| i(v1), i(v2) | −0,96 mA, −0,72 mA | Eksi işaret: kaynak devreye güç verir |

Akımları görmek için araç çubuğundaki **Çalışma noktası** (Ⓥ) düğmesine
basın: **Çıktı** paneli her düğümün gerilimini ve her parçanın akımını yazar.

**Sorular:**

1. RL'nin üstündeki etiketin adını `OUT2` yapın ve çalışma noktasını
   yeniden hesaplayın. Simülasyon ne der, neden? (RL.1 artık yalnızca bir
   etikete bağlıdır.)
2. Geri alın (Ctrl+Z). V1'in değerini 15 V yapın. v(out) kaç volt olur?
   (Thevenin: (15 · 20 − 12 · 10) / 30 = 6 V ve 6,67 kΩ; RL ile
   6 · 10 / 16,67 = **3,6 V**.)
3. Geri alın. Kütüphaneden bir **Güç sembolü +5V** yerleştirip RL'nin üst
   ucuna bağlayın ve çalışma noktasını yeniden hesaplayın. v(+5v) kaç volt
   çıkar, neden 5 V değil? (Güç sembolü gerilim vermez, yalnızca ad verir.
   O net artık OUT ile aynı nettir ve 2,4 V'tur; net, güç sembolünün adını
   alır.)

Bunlar da birer komuttur: güç sembolü ve etiket `schematic.add_component`
ile (`"kind": "power_port"` ya da `"net_label"`, `"value": "+12V"`), adı
değiştirmek `schematic.set_value` ile yapılır.

### Yazdırma, PDF ve malzeme listesi

**Dosya** menüsündeki üç komut, devreyi kâğıda ve bir tabloya aktarır:

| Komut | Ne yapar |
|---|---|
| **PDF olarak dışa aktar…** | Şema sayfasını (çerçeve, bölge numaraları ve antetle) gerçek ölçüsünde bir PDF'e yazar; ardından malzeme listesi sayfaları gelir |
| **Yazdır…** (Ctrl+P, araç çubuğunda yazıcı simgesi) | Aynı PDF'i sistemin PDF görüntüleyicisinde açar; yazdırma oradan yapılır. Tarayıcı sürümünde PDF indirilir |
| **Malzeme listesi…** | Parçaları sipariş satırları halinde gösterir; listeyi **CSV** dosyası (Excel, LibreOffice) ya da PDF olarak kaydeder |

* PDF'te bir ızgara aralığı 2,54 mm'dir; sayfa ekranda gördüğünüz çizim
  sayfasıyla aynıdır (A4, parçalar sığmazsa A3 … A0). Yazdırırken
  görüntüleyicide **Gerçek boyut** (%100) ya da **Sayfaya sığdır**
  seçebilirsiniz.
* Antetteki yazılar ve malzeme listesinin başlıkları programın diliyle
  yazılır (Türkçe arayüzde Türkçe).
* Malzeme listesinde aynı tür, değer ve parametredeki parçalar tek satırdır
  (ör. iki tane 10 kΩ direnç: `R1, RL`). Toprak, güç sembolleri ve net
  etiketleri hiç listelenmez. Gerilim ve akım kaynakları devreyi besleyen
  laboratuvar cihazlarını temsil ettiği için yalnızca **Kaynakları da
  listele** işaretlenince listelenir.
* Türkçe arayüzde CSV dosyası noktalı virgülle (`;`) ayrılır; Excel'in
  Türkçe ayarları dosyayı doğrudan sütunlara böler.

![Malzeme listesi penceresi](../screenshots/desktop-tr-bom.png)

**Alıştırma:** **Dosya → Örnekler → Ayrık ±12 V besleme** devresini açın ve
**Dosya → Malzeme listesi…** penceresine bakın. Ardından **PDF olarak dışa
aktar…** ile `besleme.pdf` adıyla kaydedip açın.

**Beklenen sonuç:**

| | Satır | Parça | Satırlar |
|---|---|---|---|
| Kaynaklar olmadan | 2 | 3 | `R1, RL` 10k Direnç · `R2` 20k Direnç |
| **Kaynakları da listele** ile | 3 | 5 | ayrıca `V1, V2` 12V Gerilim kaynağı |

PDF iki sayfadır: 1. sayfa A4 yatay şema, 2. sayfa malzeme listesi.

![PDF'in şema sayfası](../screenshots/pdf-tr-sheet.png)

![PDF'in malzeme listesi sayfası](../screenshots/pdf-tr-bom.png)

**Sorular:**

1. R2'nin değerini 10k yapın. Malzeme listesi kaç satır olur? (Bir satır:
   `R1, R2, RL`, adet 3.)
2. Neden güç sembolleri (+12V, −12V) ve OUT etiketleri listede yok?
   (Bunlar parça değil, yalnızca bir netin adıdır; karta lehimlenmezler.)
3. Antetteki **Parça sayısı** neden 5? (13 bileşenden 8'i toprak, güç
   sembolü ya da etikettir; kaynaklar parça sayısına girer.)

Konsoldan: `design.bom {"include_sources": true, "lang": "tr"}` satırları
ve CSV metnini, `document.export_pdf {"path": "besleme.pdf", "lang": "tr"}`
PDF dosyasını verir.

## 9. Baskı devre kartı (PCB)

Şemadaki her parçanın kartta bir **ayak izi** (kılıf, İngilizce
*footprint*) vardır: lehim pedleri, delikler, parçanın beyaz baskıdaki
(serigrafi) çizimi ve parçanın kaplayacağı alan (courtyard). Her parça
türü kendiliğinden yaygın bir kılıf alır:

| Parça | Varsayılan ayak izi |
|---|---|
| Direnç | AXIAL-10.16 (yatık, bacak aralığı 10,16 mm = 0,4 inç) |
| Kondansatör | 1 µF'tan küçükse CERAMIC-5.08; büyükse RADIAL (elektrolitik, + ucu 1 numaralı ped) |
| Bobin | AXIAL-12.7 |
| Diyot / zener / LED | DO-41 / DO-35 / LED-5MM (1 numaralı kare ped katottur) |
| Transistör, MOSFET | TO-92 (bacak sırası E-B-C, MOSFET'te S-G-D) |
| Op-amp | DIP-8 (2: − giriş, 3: + giriş, 6: çıkış; gerçek op-amp'ta 7: V+, 4: V−; LM358 gibi ikili kılıflarda 1: çıkış, 8: V+) |
| Anahtar, komütatör | HEADER-1X2 / HEADER-1X3 (panel anahtarı için konnektör) |
| Buton, röle, sigorta | TACT-6X6, RELAY-SPDT, AXIAL-15.24 |
| Kaynaklar, lamba, motor | TERMINAL-2 (vidalı klemens: kart dışından gelir) |

Toprak, güç sembolleri ve net etiketleri parça değildir, karta gelmez.
Kontrollü ve davranışsal kaynaklar yalnızca simülasyon modelidir;
onlar da gelmez. Kütüphanede SMD kılıflar da vardır: CHIP-0402 … CHIP-2512
(direnç ve kondansatör), SOD-123, SOT-23, SOT-223, SOIC-8 … SOIC-28. Ayak
izleri paket ölçülerinden program içinde hesaplanır.

### Alıştırma 22: Şemadan karta

1. **Dosya → Örnekler → Transistörler → Ortak emetörlü yükselteç**
   örneğini açın ve **PCB** sekmesine geçin. Kart boştur.
2. **Şemadan güncelle** düğmesine tıklayın. Parçalar kılıflarıyla karta
   gelir ve şemadaki düzene benzer biçimde, üst üste binmeden yerleşir.
   Kart (mor çerçeve) parçalara göre boyutlanır.
3. İnce beyaz çizgiler (**ratsnest**) henüz yapılmamış bağlantılardır:
   her net için pedleri en kısa yoldan birleştirirler. Durum çubuğu kaç
   bağlantı kaldığını ve toplam uzunluğunu gösterir. Parçaları
   birbirine yaklaştırdıkça bu uzunluk kısalır.
4. Bir parçayı sürükleyerek taşıyın (1,27 mm ızgaraya oturur).
   Seçiliyken **R** 90° döndürür, **F** kartın alt yüzüne çevirir, ok
   tuşları bir ızgara adımı kaydırır. Alt yüzdeki parçanın serigrafisi
   mor, SMD pedleri mavi çizilir.
5. Q1'i seçin. **Özellikler** panelinde **Ayak izi** listesinden
   **SOT-23**'ü seçin. Kart artık şemanın gerisindedir: **Şemadan
   güncelle** düğmesi vurgulanır. Tıklayınca Q1 küçük SMD kılıfına geçer,
   yeri değişmez.
6. **Kart** kutularına 40 × 30 yazın. Kartın dışında kalan parçalar
   kırmızı çerçeveyle işaretlenir, durum çubuğunda kural ihlallerinin
   sayısı kırmızıyla görünür. **Yerleştir** parçaları yeniden dizer ve kartı onlara
   göre büyütür.

![Kart ve ratsnest](../screenshots/desktop-tr-pcb-board.png)

![Transistörün ayak izi seçenekleri](../screenshots/desktop-tr-pcb-footprint.png)

![Yakından: pedler, delikler ve serigrafi](../screenshots/desktop-tr-pcb-zoom.png)

**Beklenen sonuçlar:**

| Ölçü | Değer |
|---|---|
| Karttaki parça | 8 (C1, Q1, R1, R2, RC, RE, V1, V2) |
| Kart boyutu | 60 × 41 mm |
| Net / yapılacak bağlantı | 6 net, 11 bağlantı (≈ 170 mm) |
| C1 (10 µF) / V1 | RADIAL-2.5-D6.3 / TERMINAL-2 |
| 40 × 30 mm kartta | 4 yerleşim sorunu |

**Sorular:**

1. V1 ve V2 neden vidalı klemens (TERMINAL-2) olarak geldi? (Besleme ve
   sinyal üreteci kartın üstünde değildir; karta kabloyla bağlanır.)
2. TO-92 kılıfında 1 numaralı ped hangi bacaktır? (Emetör: varsayılan
   sıra E-B-C'dir. Kullandığınız transistörün veri sayfasındaki sıra
   farklıysa konsoldan değiştirin:
   `schematic.set_footprint {"ref": "Q1", "footprint": "TO-92", "pins": {"C": "1", "B": "2", "E": "3"}}`.)
3. Bir direnci **F** ile alt yüze çevirdiğinizde pedleri neden gri kalır,
   CHIP-0805 kılıfında ise maviye döner? (Bacaklı parçanın pedleri
   delikten geçer ve iki yüzde de bakırdır; SMD pedi yalnızca parçanın
   durduğu yüzdedir.)

**İpuçları:** Malzeme listesinde (**Dosya → Malzeme listesi…**) artık
**Ayak izi** sütunu vardır; aynı değerdeki iki direnç farklı kılıflarda ise
ayrı satırlarda listelenir. Bir parçayı kartın dışında tutmak için ayak izi
listesinden **Kartta yok**'u seçin. Konsoldan: `pcb.update_from_schematic {}`
kartı günceller, `pcb.inspect {}` parçaları, pedleri, netleri ve yapılacak
bağlantıları verir, `verify.drc {}` yerleşim sorunlarını listeler.

### Alıştırma 23: Bakır yollar ve kural denetimi

Ratsnest'teki her bağlantı kartta bir **bakır yol** (iz, İngilizce
*trace*) olmalıdır. Yollar alt (mavi) ya da üst (kırmızı) bakır katmanda
çizilir; iki katmanı **via** denen kaplamalı küçük bir delik birleştirir.
Bacaklı parçaların pedleri iki katmanda da bakırdır.

1. Ortak emetörlü yükselteç örneğini açın, **PCB** sekmesinde **Şemadan
   güncelle**'ye tıklayın (Alıştırma 22'deki gibi; Q1 TO-92 kalsın).
2. İkinci araç satırında **Yol çiz**'i seçin (ya da **W**). **Katman**:
   **Alt**, **Genişlik**: 0,5 mm (kartın varsayılanı). C1'in kare pedine
   (1, + ucu) tıklayın: durum çubuğunda "in neti çiziliyor" yazar. Biraz
   sola tıklayıp bir köşe ekleyin, sonra V1'in 1 numaralı pedine
   tıklayın. Yol düz gider, son kısmı 45° kırılır; aynı netin pedine
   tıklayınca yol biter ve o bağlantının ince beyaz çizgisi kaybolur:
   **10 bağlantı** kalır. İmleç aynı netin bir pedinin üstündeyken yol
   pedin ortasına yapışır.
3. Çizerken **Backspace** son köşeyi geri alır, **Esc** yoldan vazgeçer,
   çift tık yolu olduğu yerde bitirir. **L** katmanı değiştirir: o ana
   kadar çizilen kısım bırakılır, ucuna bir via konur ve yol öbür
   katmanda devam eder.
4. Bilerek hata yapın: V1'in 2 numaralı pedinden aşağı inip R2'nin
   sağdaki (2) pedine giden düz bir yol çizin. Yol R2'nin öbür pedinin
   üstünden geçer. O noktada kırmızı ⊗ işareti belirir, durum çubuğu
   **1 kural ihlali** der; işaretin üstüne gelince **Kısa devre: R2.1
   (b) touches trace…** yazar. **Ctrl+Z** yolu geri alır.
5. **Seç** aracında (W) bir hava teline (ince beyaz çizgi) çift tıklayın:
   o bağlantı öbür netlerin pedlerinden ve kart kenarından uzak durarak
   kendiliğinden çizilir. Bir yola tıklayıp **Del** ile silebilirsiniz.
6. **Yolları kaldır**, sonra **Otomatik yönlendir**: bütün bağlantılar en
   kısadan başlayarak çizilir. Çıktı panelinde "11 bağlantı çizildi, 0
   bağlantıya yol bulunamadı" yazar. Aynı netin ikinci yolu ilkine
   T biçiminde bağlanabilir. **Kuralları denetle** (DRC) "0 ihlal, 0
   bağlantı henüz çizilmedi" der.
7. Evde aşındırılacak tek yüzlü bir kartta bakır yalnızca alttadır.
   Konsolda `pcb.unroute {}` ve sonra
   `pcb.autoroute {"layers": ["bottom"]}` yazın: bu kartın 11 bağlantısı
   da yalnızca alt katmanda çizilebilir.
8. Üreticinin kuralları daha sıkı olabilir. Konsolda
   `pcb.set_rules {"min_clearance": 0.5}` yazıp **Kuralları denetle**'ye
   tıklayın: bu kez **7 ihlal** bulunur ve hepsi kartta işaretlenir.

![Otomatik yönlendirilmiş kart](../screenshots/desktop-tr-pcb-routed.png)

![Elle yol çizimi: yol pedin ortasına yapışır](../screenshots/desktop-tr-pcb-route-draft.png)

![Kısa devre işareti](../screenshots/desktop-tr-pcb-drc.png)

**Beklenen sonuçlar:**

| Ölçü | Değer |
|---|---|
| Elle çizilen ilk yoldan sonra | 10 bağlantı kalır, ihlal yok |
| R2.1'in üstünden geçen yol | 1 ihlal: kısa devre |
| Otomatik yönlendirme | 11 bağlantı çizildi, 0 başarısız, 0 ihlal |
| Yalnızca alt katman | 11 bağlantının hepsi altta |
| En az aralık 0,5 mm | 7 ihlal; 2'si Q1'in kendi pedleri arasında (0,22 mm) |

**Sorular:**

1. Yollar neden 90° değil de 45° köşelerle döner? (Yol kısalır; dar açılı
   köşeler üretimde ve yüksek frekansta sorun çıkarabilir. Bu yaygın bir
   kart tasarımı alışkanlığıdır.)
2. Otomatik yönlendirici neden önce alt katmanı dener? (Bacaklı parçalar
   üst yüzde durur, alt yüz lehim yüzüdür; tek yüzlü kartta bakır yalnızca
   alttadır.)
3. 0,5 mm kuralında Q1'in kendi pedleri neden ihlal sayılır, yollar
   değişmeden? (TO-92 pedleri 1,27 mm aralıklı ve 1,05 mm geniştir; aradaki
   bakır boşluğu 0,22 mm'dir. Böyle bir üreticiyle çalışacaksanız Q1 için
   pedleri daha seyrek bir kılıf seçmeniz gerekir.)

**İpuçları:** Yol genişliği akıma göre seçilir: birkaç yüz mA için 0,5 mm
yeterlidir; motor ve lamba gibi amper düzeyindeki yükler için 1–1,5 mm
seçin. Konsoldan: `pcb.route_connection {"from": "R1.2", "to": "Q1.2"}`
tek bir bağlantıyı çizer, `pcb.add_via {"x": 20, "y": 10}` bir via koyar,
`pcb.delete {"traces": [0]}` bir yolu siler, `pcb.rules {}` kartın
kurallarını gösterir, `verify.drc {}` her ihlali konumuyla listeler.

### Alıştırma 24: Toprak alanı ve üretim dosyaları

Kartın boş kalan bakırını bir nete, çoğunlukla toprağa bağlamak yaygın
bir alışkanlıktır: buna **bakır dolgu** ya da **toprak alanı** denir
(İngilizce *copper pour*, *ground plane*). Toprak yolları kısalır,
gürültü azalır, aşındırma sırasında daha az bakır eritilir. Kart bitince
üreticiye **Gerber** dosyaları (her katmanın çizimi) ve bir **delik
dosyası** (Excellon) gönderilir.

1. Alıştırma 23'teki kartla devam edin: ortak emetörlü yükselteç,
   **Otomatik yönlendir** ile 11 bağlantısı çizilmiş. **Katman** **Alt**
   olsun.
2. İkinci araç satırında **Bakır dolgu**'ya tıklayın, listeden **Toprak
   (0)**'ı seçin. Kartın alt yüzü mavi bakırla dolar. Çıktı panelinde
   "Bakır dolgu, Toprak (0): 1 parçada 2195.31 mm²" yazar.
3. Dolguya yakından bakın (fare tekerleği): öbür netlerin yollarının ve
   pedlerinin çevresinde 0,3 mm'lik bir boşluk kalır; kart kenarından da
   uzak durulur. Toprak pedleri dolguya dört kısa kolla bağlanır: buna
   **ısıl bağlantı** (*thermal relief*) denir. Kollar lehimlerken ısının
   dolguya kaçmasını azaltır. RC ile V2 arasında aynı netin iki yolunun
   kapattığı küçük alan boş kalır: oraya toprak ulaşamaz, bağlantısız
   bakır adacığı bırakılmaz.
4. RE'yi biraz yukarı sürükleyin: dolgu yeni yerlere göre kendiliğinden
   yeniden hesaplanır. **Ctrl+Z** eski hâline döndürür. **Kuralları
   denetle**: "0 ihlal, 0 bağlantı henüz çizilmedi".
5. **Dosya → Üretim dosyaları (Gerber)…** ile bir ZIP dosyası kaydedin
   (tarayıcıda indirilir). İçinde 9 dosya vardır:

   | Dosya | İçerik |
   |---|---|
   | `copper_top.gbr`, `copper_bottom.gbr` | üst ve alt bakır: pedler, yollar, dolgu |
   | `soldermask_top.gbr`, `soldermask_bottom.gbr` | lehim maskesindeki açıklıklar (pedlerin 0,05 mm fazlası; vialar kapalı) |
   | `silkscreen_top.gbr`, `silkscreen_bottom.gbr` | beyaz baskı: parça çizimleri ve R1, Q1 gibi adlar |
   | `outline.gbr` | kart kenarı |
   | `drill_plated.drl` | kaplamalı deliklerin yerleri ve çapları |
   | `README.txt` | kart ölçüsü ve dosyaların listesi |

   Çizilmemiş bağlantı ya da kural ihlali varsa çıktı paneli uyarır;
   dosyalar yine de yazılır.
6. ZIP'i bir kart üreticisinin sitesine yükleyebilir ya da herhangi bir
   Gerber görüntüleyiciyle açabilirsiniz. Konsoldan:
   `pcb.export_fab {"path": "kart.zip"}`.

![Toprak alanı dolgusu](../screenshots/desktop-tr-pcb-pour.png)

![Üretim dosyalarını kaydetmek](../screenshots/desktop-tr-pcb-gerber.png)

**Beklenen sonuçlar:**

| Ölçü | Değer |
|---|---|
| Toprak dolgusu (alt katman) | 1 parça, 2195,31 mm², 0 ihlal |
| Delikler | 17 delik, 3 çap: 0,7 mm × 3 (Q1), 0,8 mm × 10 (dirençler, C1), 1,3 mm × 4 (V1, V2 klemensleri) |
| Yollar kaldırılınca (dolgu varken) | 8 bağlantı kalır; otomatik yönlendirme 8'ini de çizer, 0 ihlal |
| Üretim paketi | 9 dosya; aynı kart her seferinde aynı dosyaları verir |

**Sorular:**

1. Dolgu neden öbür netlerin bakırından 0,3 mm uzak durur? (Kartın yol
   aralığı kuralıdır; daha yakın bakır üretimde kısa devre yapabilir.
   `pcb.add_pour {"net": "0", "clearance": 0.5}` daha geniş bir boşluk
   bırakır.)
2. Toprak pedleri neden dolguya tam değil de dört kolla bağlanır? (Geniş
   bakır ısıyı hızla çeker; lehim pedi ısıtamaz ve soğuk lehim olur.)
3. Dolgu varken toprak yolları gerekli mi? (Hayır: dolgu toprak
   pedlerini birbirine bağlar. **Yolları kaldır**'a tıklayın: dolgu
   kendiliğinden yeniden hesaplanır ve durum çubuğu 11 değil **8
   bağlantı** yapılacak der; toprağın 3 bağlantısını dolgu yapmıştır.
   **Otomatik yönlendir** kalan 8 bağlantıyı çizer, dolgu yeni yollardan
   uzaklaşır ve ihlal kalmaz.)

**İpuçları:** Üst katmana dolgu için önce **Katman**'ı **Üst** yapın.
**Bakır dolgu → Bütün dolguları kaldır** dolguları siler;
`pcb.remove_pour {"pour": 0}` yalnızca birini siler. `pcb.inspect {}`
dolguların netini, katmanını ve alanını listeler. Dolgu kartın tamamını
değil yalnızca bir bölgesini kaplasın isterseniz köşelerini verin:
`pcb.add_pour {"net": "0", "points": [[5, 5], [30, 5], [30, 20], [5, 20]]}`.

### Alıştırma 37: Kartın tamamı tek dosyada (IPC-2581)

**Amaç:** Kartı üretecek ve parçaları dizecek firmaya her şeyi tek dosyada
vermek.

Gerber paketi 9 dosyadır ve yalnızca *çizim* taşır: hangi pedin hangi
parçanın hangi bacağı olduğunu, hangi bakırın toprak olduğunu bilmez.
**IPC-2581** aynı kartı tek bir XML dosyasında, anlamıyla birlikte yazar:
katman yığını, bakır ve netleri, delikler, kılıflar, parçaların yeri ve
açısı, bağlantı listesi ve malzeme listesi. Açık bir standarttır; birçok
kart üreticisi Gerber'in yanında ya da yerine bunu kabul eder.

**Adımlar:**

1. Alıştırma 24'teki kartı açın: `ce_amplifier` örneği, otomatik
   yönlendirilmiş, alt yüzünde toprak dolgusu var.
2. **Dosya → Kart dosyası (IPC-2581)…** ile kaydedin (tarayıcıda
   indirilir). Çıktı panelinde "IPC-2581 dosyası yazıldı: … (8 parça, 6
   net, 17 delik)" yazar.
3. Dosyayı bir metin düzenleyicide ya da tarayıcıda açın ve şunları bulun:

   | Aranacak metin | Ne anlatır |
   |---|---|
   | `<StackupLayer` | üç katman: 0,035 mm bakır, 1,53 mm FR-4, 0,035 mm bakır; toplam 1,6 mm |
   | `<LogicalNet name="GND"` | toprağa bağlı dört bacak: R2, RE, V1 ve V2'nin 2 numaralı pedleri |
   | `<Component refDes="Q1"` | Q1'in kılıfı (TO-92), yüzü (TOP) ve milimetre olarak yeri |
   | `<BomItem` | malzeme listesi: 7 satır, 8 parça |

4. Kart sekmesinde Q1'i seçip alt yüze alın ve 90° çevirin, dosyayı yeniden
   yazın. Q1'in satırında artık `rotation="270" mirror="true"` vardır:
   parça önce çevrilir, sonra aynalanır. Alttaki parçanın açısı bu yüzden
   ters yönde yazılır. **Ctrl+Z** ile geri alın.
5. Şemada RC'yi `5.6k` yapın ama kartı güncellemeyin. Dosyayı yazınca panel
   "karttaki 1 parça şemadan farklı" diye uyarır. **Şemadan güncelle**
   uyarıyı giderir.

Konsoldan: `pcb.export_ipc2581 {"path": "kart.xml", "revision": "A", "date":
"2026-12-24T09:30:00Z"}`. Tarih verilmezse dosyaya 1980 yılı yazılır (aynı
kart her zaman aynı dosyayı versin diye); menü bilgisayarın saatini kullanır.

![IPC-2581 dosyasını kaydetmek](../screenshots/desktop-tr-pcb-ipc2581.png)

**Beklenen sonuçlar:**

| Ölçü | Değer |
|---|---|
| Parça, kılıf çeşidi | 8 parça, 4 kılıf |
| Net, delik | 6 net, 17 delik (Alıştırma 24'teki delik dosyasıyla aynı) |
| Malzeme listesi | 7 satır: V1 ve V2 aynı klemens olduğu için tek satırdır |

**Sorular:**

1. V1 ve V2 neden malzeme listesinde gerilim kaynağı değil de klemens
   (`TERMINAL-2`)? (Kartta kaynağın kendisi yoktur; kablolarının
   bağlandığı klemens vardır.)
2. Üretici bağlantı listesini ne için kullanır? (Boş kartta her netin
   gerçekten bağlı, komşusundan gerçekten ayrı olduğunu elektriksel olarak
   ölçmek için.)
3. Dosyada `TOP_PASTE` katmanı var ama içi neden boş? (Lehim pastası
   yalnızca yüzey montaj pedlerine sürülür; bu kartın bütün parçaları
   deliklidir. Bir direncin ayak izini `CHIP-0805` yapıp deneyin.)

## 10. Mikrodenetleyici: Arduino Uno ve STM32

Arduino Uno kartının beyni **ATmega328P** mikrodenetleyicisidir: 16 MHz'te
çalışan 8 bitlik bir işlemci, 32 KB program belleği (flash), 2 KB veri
belleği (SRAM) ve dışarıya açılan **pinler**. **Mikrodenetleyici**
sekmesinde bu işlemciyi AVR **assembly** diliyle programlar, komut komut
çalıştırır, kayıtlarını ve pinlerini izlersiniz. Bu sekmede
program bir devreye bağlanmadan çalışır; aynı programı şemadaki bir
Arduino Uno'ya yükleyip devreyle birlikte çalıştırmayı Alıştırma 27'de
göreceksiniz. 32 bitlik bir ARM işlemcisi (STM32F103) Alıştırma 38 ve
39'da, onun kartı (Blue Pill) şemada bir parça olarak Alıştırma
40'tadır.

Temel kavramlar:

| Kavram | Açıklama |
|---|---|
| Kayıt (r0–r31) | İşlemcinin içindeki 32 adet 8 bitlik hızlı bellek hücresi |
| Komut | `ldi r16, 5` (r16'ya 5 yükle), `inc r16` (1 artır), `sbi PORTB, 5` (bit yap) gibi tek bir iş |
| Çevrim | Saatin bir tıkı: 16 MHz'te 62,5 ns. Komutların çoğu 1, atlamalar 2, `rcall` 3, `ret` 4 çevrim sürer |
| Etiket | `loop:` gibi bir ad: atlama komutları (`rjmp loop`) oraya gider |
| SREG | Durum kaydı: sonucun sıfır (Z), negatif (N), elde (C) olup olmadığını tutar; dallanmalar (`brne`) buna bakar |
| DDRx, PORTx, PINx | Port kayıtları: DDR pinin çıkış mı giriş mi olduğunu, PORT çıkış değerini (girişte pull-up'ı), PIN okunan değeri tutar |
| Yığın (SP) | `rcall` dönüş adresini, `push` bir kaydı SRAM'in sonundaki yığına koyar |
| Kesme | Bir olay (butona basılması) olunca işlemci o anki işini bırakıp bir alt programa (`reti` ile dönen) gider |

Arduino pin numaraları ile işlemcinin pin adları: D0–D7 = PD0–PD7,
D8–D13 = PB0–PB5 (13. pindeki LED = **PB5**), A0–A5 = PC0–PC5.
Sekmedeki pin kutularının altında Arduino numarası yazar.

### Alıştırma 25: LED yakıp söndürmek ve çevrim saymak

1. **Mikrodenetleyici** sekmesini açın. Solda **Yanıp sönen LED (13.
   pin)** örneği hazır gelir. **Derle ve yükle**'ye tıklayın: çıktı
   panelinde "Program yüklendi: 14 sözcük." yazar ve ilk komutun satırı
   renklenir.
2. **Adım**'a üç kez tıklayın. Her tıkta bir komut çalışır ve sıradaki
   satır renklenir. Üç komuttan sonra sağda **7 çevrim · 3 komut**, **PC
   0x0008**, **SP 0x08fd** yazar: `sbi` 2, `rcall` 3 çevrim sürdü ve
   `rcall` dönüş adresini yığına koyduğu için SP 0x08ff'ten iki azaldı.
   **PB5 (D13)** kutusu kırmızı dolar: LED yandı.
3. **Çalıştır**'a tıklayın (Hız ×1 = gerçek zaman). LED yaklaşık saniyede
   iki kez yanıp söner. **Duraklat** ile durdurun.
4. Bekleme süresini hesaplayın. En içteki döngü (`dec r16` 1 çevrim +
   `brne w1` 2 çevrim) 255 kez döner: 255 × 3 − 1 = 764 çevrim. Bütün
   `wait` alt programı ve döngünün kendisi birlikte **4 112 714 çevrim**
   tutar, yani 4 112 714 / 16 000 000 = **257,04 ms**. LED her 257 ms'de
   bir durum değiştirir; yanıp sönme frekansı 1 / (2 × 0,257 s) ≈ 1,95 Hz.
5. `ldi r18, 21` satırındaki 21'i 42 yapın ve yeniden **Derle ve
   yükle**: LED iki kat yavaş yanıp söner.
6. Bir hata yapın: `ldi r5, 1` yazıp derleyin. Satır kırmızıya boyanır,
   çıktı panelinde "Satır …: this instruction takes r16..r31, not r5"
   yazar: `ldi` yalnızca r16–r31 kayıtlarıyla çalışır.
7. **Örnekler → Kesme ile sayaç**'ı seçin ve **Çalıştır**'a tıklayın.
   İşlemci uyur (SREG'de yalnız **I** yanar). **PD2 (D2)** kutusuna
   tıklayın: pine dışarıdan 0 verilir, yani butona basılmış olur. Düşen
   kenar INT0 kesmesini çalıştırır, r20 bir artar ve PB0–PB5 sayıyı
   ikilik düzende gösterir. Her tıklama pini sırayla 0 (basılı), 1 ve
   serbest yapar; yeniden basmak için kutuya iki kez tıklayıp sonra bir
   kez daha tıklayın. Üç basıştan sonra r20 = 03, PB0 ve PB1 yanar.
8. **HEX kaydet…** programı Intel HEX dosyası olarak kaydeder. Bu dosya
   gerçek bir Arduino Uno'ya `avrdude` gibi bir yükleme aracıyla
   yazılabilir.

![Adım adım çalıştırma: sıradaki satır renkli, PB5 yanık](../screenshots/desktop-tr-mcu-step.png)

![Kesme ile sayaç: üç basıştan sonra r20 = 3](../screenshots/desktop-tr-mcu-counter.png)

**Beklenen sonuçlar:**

| Ölçü | Değer |
|---|---|
| Program boyu | 14 sözcük (28 bayt) |
| Üç adımdan sonra | 7 çevrim, PC 0x0008, SP 0x08fd, PB5 = 1 |
| LED'in iki değişimi arası | 4 112 714 çevrim = 257,04 ms |
| Üç basıştan sonra (sayaç) | r20 = 3, PB0 ve PB1 yanık |

**Sorular:**

1. `sbi PINB, PINB5` neden LED'i tersine çevirir? (ATmega328P'de PIN
   kaydına 1 yazmak PORT kaydındaki o biti tersine çevirir. Bu bir
   okuma kaydına yazmak gibi görünse de veri sayfasında tanımlı bir
   özelliktir.)
2. Kesme ile sayaçta `sleep` ne işe yarar? (İşlemci bir kesme gelene kadar
   komut çalıştırmaz; gerçek devrede akım çekişi düşer. Kesme biter,
   `reti` ile `sleep`'ten sonraki satıra dönülür.)
3. Butonun pull-up direnci neden gerekli? (`sbi PORTD, PD2` girişteki
   iç pull-up direncini açar: buton basılı değilken pin 1 okunur, basınca
   0'a çekilir. Pull-up olmadan pin boşta kalır ve seviyesi belirsizdir.)

**İpuçları:** Sayılar `42`, `0x2A`, `$2A`, `0b101010` ya da `'A'` diye
yazılabilir; `lo8(x)` / `hi8(x)` 16 bitlik bir sayının alt ve üst
baytıdır. `.equ SURE = 21` bir ad tanımlar, `.def sayac = r20` bir kayda
ad verir, `.db 1, 2, 3` program belleğine tablo yazar (`lpm` ile okunur;
etiketi 2 ile çarpın: `ldi ZL, lo8(tablo*2)`). Konsoldan:
`mcu.run {"source": "...", "max_cycles": 1000000}` programı baştan
çalıştırıp her pin değişimini zamanıyla listeler; `mcu.assemble` Intel
HEX'i verir.

### Alıştırma 26: Zamanlayıcı, seri port, ADC ve PWM

Gerçek programlar beklemeyi döngüyle değil **zamanlayıcıyla** yapar,
sonuçlarını **seri porttan** bilgisayara yazar ve **analog girişlerden**
gerilim okur. Bu alıştırmada üçünü de görürsünüz. Sağ paneldeki
**Analog girişler**, **PWM çıkışları** ve **Zamanlayıcılar** bölümlerini
görmek için paneli aşağı kaydırın.

1. **Örnekler → Zamanlayıcı kesmesiyle yanıp sönme (1 Hz)**'yi seçin,
   **Derle ve yükle**, sonra **Çalıştır**. LED 0,5 s yanık, 0,5 s sönük
   kalır. **Zamanlayıcılar** bölümünde "Timer1: CTC, saat / 256, TCNT …"
   yazar. Hesap: 16 MHz / 256 = 62 500 sayım/s; sayaç 0'dan OCR1A =
   31 249'a kadar 31 250 sayım yapıp kesme verir: 31 250 / 62 500 =
   **0,5 s = 8 000 000 çevrim**. İşlemci kesmeler arasında `sleep` ile
   uyur; bekleme süresi artık komutların çevrim sayısına bağlı değildir.
2. **Örnekler → Potansiyometre (ADC): seri port ve PWM**'yi seçin, **Derle
   ve yükle** ve **Çalıştır**. Program yaklaşık her 100 ms'de A0'ı
   okur, değeri **Seri monitör**'e yazar ve D6'daki PWM'in görev oranını
   ona göre ayarlar. Seri monitörün başlığında **9615 baud** yazar.
3. **A0** sürgüsünün yanındaki kutuya tıklayın, `2.5` yazıp Enter'a
   basın. Seri monitörde **512** görünür: 2,5 V × 1024 / 5 V = 512. D6
   kutusunda `~` işareti belirir ve **PWM çıkışları** bölümünde "PD6
   (D6): 976.6 Hz, görev oranı %50.4" yazar.
4. A0'ı `1` V yapın: **204** okunur (1 × 1024 / 5 = 204,8; ADC aşağı
   yuvarlar) ve görev oranı %20.3 olur.
5. **Örnekler → Seri port: selam ve yankı**'yı seçin, **Derle ve yükle**
   ve **Çalıştır**. Seri monitörde "CircuitCraft Uno >" yazar. Alttaki
   kutuya `merhaba uno` yazıp Enter'a (ya da **Gönder**'e) basın:
   program her harfi alma kesmesinde okur, büyük harfe çevirip geri
   gönderir: **MERHABA UNO**.
6. **HEX kaydet…** ile programı kaydedin, sonra **HEX aç…** ile aynı
   dosyayı açın. Program komutlarına çözülmüş olarak görünür (ilk satır
   `rjmp PC+52`) ve aynı şekilde çalışır. Arduino IDE'de **Sketch →
   Export Compiled Binary** ile kaydedilen `.hex` dosyaları da böyle
   açılır.

![Potansiyometre örneği: A0 = 1,20 V, seri monitörde 245, D6'da PWM](../screenshots/desktop-tr-mcu-adc.png)

![Seri port örneği: selam ve büyük harfle yankı](../screenshots/desktop-tr-mcu-serial.png)

**Beklenen sonuçlar:**

| Ölçü | Değer |
|---|---|
| Zamanlayıcıyla yanıp sönme: iki değişim arası | 8 000 000 çevrim = 0,5 s |
| Seri port hızı (UBRR0 = 103) | 16 000 000 / (16 × 104) = 9615 baud |
| Bir karakterin süresi (10 bit) | 10 × 1664 = 16 640 çevrim ≈ 1,04 ms |
| A0 = 2,5 V | ADC 512, PWM görev oranı 129 / 256 = %50,4 |
| A0 = 1,0 V | ADC 204, PWM görev oranı 52 / 256 = %20,3 |
| D6'daki PWM frekansı | 16 MHz / 64 / 256 = 976,6 Hz |

**Sorular:**

1. 9600 baud istenirken neden 9615 baud çıkıyor? (Bölen tamsayıdır:
   16 000 000 / (16 × 9600) − 1 = 103,2 yerine 103 yazılır. Fark
   %0,16'dır; seri port %2'ye kadar sapmayı tolere eder.)
2. Görev oranı neden 128 / 256 değil de 129 / 256? (Hızlı PWM'de pin,
   sayaç 0'dan OCR0A'ya kadar, yani OCR0A + 1 sayım boyunca yüksek
   kalır. Bu yüzden OCR0A = 0 bile tek sayımlık kısa bir darbe verir.)
3. Program ADC sonucunu PWM'e yazarken neden iki kez sağa kaydırıyor?
   (ADC 10 bitlik, 0–1023; OCR0A 8 bitlik, 0–255. 4'e bölmek aralığı
   eşler.)

**İpuçları:** Konsoldan `mcu.run {"source": "...", "max_cycles": 2000000,
"inputs": [{"at_us": 0, "pin": "PC0", "volts": 2.5}]}` analog
gerilim verir; `{"at_us": 1000, "serial": "ok"}` seri porta metin
gönderir. Yanıtta `serial` (gelen metin), `pwm`, `timers`, `adc` ve
`usart` alanları vardır. `mcu.serial_send {"text": "..."}` çalışan
programa metin gönderir.

### Alıştırma 27: Şemada Arduino Uno

Şimdiye kadar program tek başına çalıştı. Bu alıştırmada Arduino Uno
kartı **şemada bir parçadır**: pinleri dirençlere, LED'lere ve
butonlara kablolanır, program devreyle birlikte çalışır.

1. **Dosya → Örnekler → Mikrodenetleyiciler → Arduino Uno** devresini
   açın. U1 kartının programı üç iş yapar:
   * **LED1** (D13) saniyede bir yanıp söner,
   * **S1** butonu (D2, iç pull-up ile) basılıyken **LED2** (D8) yanar,
   * **A0**'daki gerilim ölçülür, seri porta yazılır ve **LED3**'ün
     (D6) parlaklığını PWM ile ayarlar. V1 kaynağı A0'a yavaşça değişen
     bir gerilim verir (2,5 V ± 2,4 V, 4 saniyede bir tur).
2. Devre açılınca 10 ms'lik geçici durum analizi çalışır. **Osiloskop**
   sekmesinde `v(pwm)` kare dalgasını görürsünüz: 0 ile **4,78 V**
   arasında, frekansı **976,6 Hz**. Pin 5 V değil 4,78 V verir, çünkü
   pinin iç direnci (yaklaşık 25 Ω) üzerinden 8,7 mA akar.
3. **Şema** sekmesine dönün ve **F6** ile canlı simülasyonu başlatın.
   Kartın üzerindeki küçük LED, D13 ile birlikte yanıp söner. S1'i
   basılı tutun: LED2 yanar. LED3 yavaşça parlayıp söner.
4. U1'e tıklayın. **Özellikler** panelindeki **Seri monitör**'de ADC
   değerleri akar: V1 yükselince 1000'e yaklaşır, düşünce 20'lere iner.
5. Kendi programınızı yükleyin: **Mikrodenetleyici** sekmesini açın
   (solda yanıp sönen LED programı hazırdır) ve **U1 kartına yükle**'ye
   tıklayın. "Program U1 kartına yüklendi: 14 sözcük." yazar ve canlı
   simülasyon baştan başlar. Artık yalnızca D13 yanıp söner. **Ctrl+Z**
   eski programı geri getirir.

![Canlı simülasyon: S1 basılı, LED'ler yanık, seri monitörde ADC değerleri](../screenshots/desktop-tr-uno-live.png)

![Osiloskopta D6'daki PWM](../screenshots/desktop-tr-uno-scope.png)

**Beklenen sonuçlar:**

| Ölçü | Değer |
|---|---|
| İlk seri satır (A0 = 2,5 V) | 512 |
| D6 PWM frekansı ve görev oranı (A0 = 2,5 V) | 976,6 Hz, %50,4 |
| Pin yüksekken gerilim / LED akımı (330 Ω) | 4,78 V / 8,7 mA |
| D13'ün iki değişimi arası | 0,5 s |

**Sorular:**

1. LED3 neden sönük görünür ama osiloskopta hep aynı 4,78 V darbeleri
   vardır? (PWM gerilimi değil **süreyi** değiştirir. Göz saniyede 976
   darbeyi ayırt edemez, ortalama akımı görür.)
2. Buton basılı değilken D2 neden 5 V'tur? (Pinin içindeki yaklaşık
   35 kΩ'luk pull-up direnci pini 5 V'a çeker; buton basılınca pin GND'ye
   bağlanır.)
3. R1'i 330 Ω yerine 33 Ω yapsaydınız ne olurdu? (Akım pinin 40 mA'lik
   üst sınırını aşardı; gerçek kartta pin bozulabilir. Simülasyon bu
   sınırı denetlemez, akımı `i(led1)`'den siz kontrol edin.)

**Kendi devrenizde:** Kartı parça kütüphanesinde **Mikrodenetleyiciler**
altında bulursunuz (arama: `arduino`). **GND** pinini mutlaka toprağa
bağlayın; kart USB'den beslenir, **5V** ve **3V3** pinleri çıkıştır.
Programı olmayan kartın bütün pinleri giriştir. Bir şemada birden çok
Uno olabilir. HEX dosyası yüklemek için Mikrodenetleyici sekmesinde **HEX
aç…**, sonra **U1 kartına yükle**. Konsoldan: `mcu.flash {"ref": "U1",
"source": "..."}` ve `mcu.read_program {"ref": "U1"}`.

### Alıştırma 38: 32 bitlik bir işlemci: STM32F103 (Blue Pill)

Arduino Uno'nun işlemcisi 8 bitliktir. Bugünkü cihazların çoğunda ise 32
bitlik bir **ARM Cortex-M** bulunur. Ucuz ve yaygın "Blue Pill" kartının
çipi olan **STM32F103C8** bunlardan biridir: 72 MHz'e kadar çalışan bir
Cortex-M3, 64 KB flash ve 20 KB SRAM. Bu alıştırmada onu assembly ile
programlarsınız.

Uno'nun işlemcisinden farklar:

| Konu | ATmega328P | STM32F103C8 |
|---|---|---|
| Kayıtlar | 32 adet, 8 bitlik | r0–r12, sp, lr, pc; her biri 32 bitlik |
| Saat | 16 MHz, sabit | 8 MHz ile başlar, program 72 MHz'e çıkarır |
| Çevre birimleri | Hep açık | Her birinin saatini program açar (`RCC_APB2ENR`) |
| Pin ayarı | DDRx, PORTx | Her pin için 4 bit: `GPIOx_CRL` (0–7), `GPIOx_CRH` (8–15) |
| Programın başı | İlk komut | Vektör tablosu: yığının sonu, ilk komutun adresi, kesmelerin adresleri |
| Lojik gerilimi | 5 V | 3,3 V |

1. **Mikrodenetleyici** sekmesinde soldaki kutudan **STM32F103C8 (Blue
   Pill)** seçin. **Yanıp sönen LED (PC13)** örneği gelir; Uno için
   yazdığınız program saklanır ve çipi geri seçince döner. **Derle ve
   yükle**'ye tıklayın.
2. **Adım**'a 13 kez tıklayın. İlk dört komut C portunun saatini açar,
   sonraki beşi PC13'ü çıkış yapar. 12. komuttan sonra pinin çıkış
   değeri hâlâ 0'dır ve **LED yanar**: karttaki LED 3,3 V ile PC13
   arasındadır, bu yüzden pin 0 iken yanar. 13. komut (`str r1, [r4]`)
   pini 1 yapar ve LED söner.
3. **Çalıştır**'a tıklayın. İç döngü (`subs` 1 çevrim + `bne` 2 çevrim)
   bir milyon kez döner. Bir tur toplam **3 000 006 çevrim** sürer; çip
   8 MHz ile başladığı için bu 3 000 006 / 8 000 000 = **375,0 ms** eder.
4. **Örnekler → 72 MHz saat ve SysTick**'i seçip çalıştırın. Program 8 MHz
   kristali açar, PLL ile 9'a çarpar ve sistem saatini ona bağlar.
   **Saatler** bölümünde "PLL · çekirdek 72 MHz · APB1 36 MHz · APB2 72
   MHz" yazar. LED'i artık bir döngü değil, SysTick sayacının kesmesi
   değiştirir: 14 400 000 çevrimde bir, yani tam **200 ms**'de bir.
   Aradaki sürede işlemci `wfi` ile uyur.
5. Bu programda `movs r1, #0x12` satırındaki `0x12`'yi `0x10` yapıp
   yeniden çalıştırın. Program durur ve nedeni yazar: 72 MHz'te flash
   belleğe iki **bekleme durumu** (wait state) gerekir. Gerçek çip burada
   uyarı vermeden bozuk komutlar okurdu.
6. **Örnekler → Kesme ile sayaç (EXTI)**'yi çalıştırın. **PA0** kutusuna
   tıklayın: pine 0 verilir (butona basılır), EXTI0 kesmesi çalışır ve
   sayı PA1–PA4'te ikilik düzende görünür. Yeniden basmak için kutuya iki
   kez tıklayıp (1, sonra serbest) bir kez daha tıklayın. Üç basıştan sonra
   PA1 ve PA2 yanar.

![STM32F103: adım adım çalıştırma, PC13 = 0 iken kart LED'i yanık](../screenshots/desktop-tr-stm32-step.png)

![72 MHz saat ve SysTick kesmesi](../screenshots/desktop-tr-stm32-clock.png)

**Beklenen sonuçlar:**

| Ölçü | Değer |
|---|---|
| 12 adımdan sonra | 16 çevrim, PC 0x08000028, LED yanık |
| LED'in iki değişimi arası (8 MHz) | 3 000 006 çevrim = 375,0 ms |
| LED'in iki değişimi arası (SysTick, 72 MHz) | 14 400 000 çevrim = 200,0 ms |
| Üç basıştan sonra (sayaç) | PA1 ve PA2 yanık |

**Sorular:**

1. İlk programın C portunun saatini açan dört satırını silerseniz ne
   olur? (Pine yazılanlar kaybolur, LED yanmaz.
   Panelin altındaki not, portun saatinin kapalı olduğunu söyler. Gerçek
   kartta en sık yapılan hatalardan biridir ve orada hiçbir uyarı çıkmaz.)
2. Vektör tablosunda `main` neden `.thumb_func` ister? (Cortex-M yalnızca
   Thumb komutlarını çalıştırır ve bunu adresin en alt bitinin 1 olmasından
   anlar. `.thumb_func` etiketin tablodaki değerine bu 1'i ekletir.)
3. Döngüyle beklemek yerine SysTick kullanmanın üstünlüğü nedir? (Süre
   komutların kaç çevrim sürdüğüne bağlı kalmaz ve işlemci beklerken
   uyuyabilir.)

**İpuçları:** Yorumlar `@` ile başlar. `ldr r0, =değer` 32 bitlik herhangi
bir sayıyı ya da adresi yükler. `1:` yerel bir etikettir; `1b` geriye, `1f`
ileriye en yakın olanıdır. Kayıt adları (`GPIOC_ODR`, `RCC_CR_PLLON`)
üreticinin belgesindekilerle aynıdır. Bir HEX dosyası açtığınızda çip
dosyadaki adreslerden kendiliğinden seçilir. Konsoldan: `mcu.run {"chip":
"stm32f103c8", "source": "..."}`.

### Alıştırma 39: Zamanlayıcı, ADC ve seri port (STM32F103)

Alıştırma 26'da Uno'nun zamanlayıcısını, analog girişini ve seri portunu
kullandınız. Bu alıştırma aynı üç birimi STM32F103'te gösterir. Çip burada
da daha geniştir: dört zamanlayıcısı (TIM1–TIM4), üç seri portu
(USART1–USART3) ve 12 bitlik iki çeviricisi (ADC1, ADC2) vardır.

| Konu | ATmega328P | STM32F103C8 |
|---|---|---|
| Bir zamanlayıcının periyodu | Birkaç kip, 8 ya da 16 bit | `(PSC + 1) · (ARR + 1)` saat, hep 16 bit |
| PWM çıkışı | Pin çıkış yapılır | Pin **alternatif işlev** çıkışı yapılır (`GPIOx_CRL` / `CRH` içinde `B`) |
| Baud hızı | 16 MHz / (16 · (UBRR + 1)) | saat / `USART_BRR` |
| ADC | 10 bit: 0–1023, 5 V | 12 bit: 0–4095, 3,3 V |

1. **Mikrodenetleyici** sekmesinde çip olarak **STM32F103C8**'i seçin ve
   **Örnekler → TIM2 kesmesi ve PWM dalgası**'nı açın. **Çalıştır**'a
   tıklayın.
   * TIM2 8 MHz'i 8000'e böler ve 500 sayar: 8000 · 500 / 8 000 000 =
     **0,5 s**. Her taşmada kesme gelir ve karttaki LED değişir.
   * TIM3 PA6'da 1000 Hz'lik bir dalga üretir. PA6'nın üstünde `~` işareti
     vardır ve parlaklığı görev oranını izler: her yarım saniyede %10 artar.
     Panelde **PWM çıkışları** ve **Zamanlayıcılar** bölümlerine bakın.
2. Programı duraklatın. `0x4B444444` sayısını `0x44444444` yapıp yeniden
   çalıştırın. PA6 artık yanmaz ve panel nedenini yazar: dalga üretilir, ama
   pin alternatif işlev çıkışı olmadığı için dışarı çıkmaz. Gerçek kartta da
   LED yanmaz, ama nedenini kimse söylemez.
3. **Örnekler → Potansiyometre (ADC): seri port ve PWM**'i çalıştırın.
   Seri monitöre saniyede on kez ADC'nin verdiği sayı ve milivolt karşılığı
   yazılır. PA0'a henüz bir şey bağlı değildir; program boştaki pini 3,3
   V'un yarısı sayar (`2048 1650`), gerçek kartta ise rastgele sayılar
   görürsünüz. **Analog girişler** bölümünde PA0 sürgüsünü **1,00 V**'a
   getirin: `1241 999`. Sonra **2,50 V** yapın: `3103 2499`. PA6'nın
   parlaklığı da gerilimle birlikte değişir. (Sürgünün yanındaki kutuya
   tıklayıp değeri yazabilirsiniz.)
4. **Örnekler → Seri port: parlaklık klavyeden**'i çalıştırın. Program
   `Brightness 0-9?` diye sorar. Seri monitörün altındaki kutuya `3` yazıp
   Enter'a basın. Program rakamı geri gönderir ve PA6'nın görev oranını
   3/9 = **%33,3** yapar. `9` yazınca LED tam yanar.

![TIM2 kesmesi ve PA6'da PWM dalgası](../screenshots/desktop-tr-stm32-timer.png)

![Potansiyometre: ADC, seri monitör ve PWM](../screenshots/desktop-tr-stm32-adc.png)

**Beklenen sonuçlar:**

| Ölçü | Değer |
|---|---|
| LED'in iki değişimi arası (TIM2) | 4 000 000 çevrim = 500,0 ms |
| PA6'daki dalga | 1000,0 Hz; görev oranı %0, %10, … %100 |
| PA0 = 1,00 V | 1241, 999 mV, görev oranı %30,3 |
| PA0 = 2,50 V | 3103, 2499 mV, görev oranı %75,8 |
| Klavyeden `3` | 8888,9 Hz, görev oranı %33,3 |

**Sorular:**

1. 2,50 V için neden 2500 değil 2499 mV yazıyor? (ADC gerilimi 4096
   basamağa böler; bir basamak 3300 / 4096 = 0,81 mV'tur. 2,50 V 3103,03
   basamak eder, ADC 3103 verir; geri çevrilince 2499,97 çıkar ve program
   virgülden sonrasını atar.)
2. Seri port örneğinde `movs r1, #69` satırındaki 69'u 104 yaparsanız ne
   olur? (8 000 000 / 104 = 76 923 baud. Seri monitör kendini programın
   hızına ayarladığı için yazılar yine doğru görünür. Gerçek bir
   bilgisayarda terminal 115 200'e ayarlı kalırsa bozuk karakterler
   görünür.)
3. Birinci örnekte `TIMx_EGR` satırları neden var? (PSC'ye yazılan bölme
   sayısı ancak bir sonraki taşmada geçerli olur. `UG` bitini yazmak bu
   taşmayı hemen yapar; yoksa ilk periyot bölünmemiş saatle, yani 8000 kat
   hızlı geçer.)

**İpuçları:** `TIMx_ARR`, `USARTx_DR`, `ADCx_CR2` gibi adlar birimin
başlangıcından uzaklıktır: `ldr r5, =TIM3_BASE` ve `str r1, [r5,
#TIMx_ARR]`. TIM2'nin kesmesinin vektör tablosundaki yeri `.space (14 +
TIM2_IRQn) * 4` ile bulunur. Program birden çok USART'ı açarsa seri
monitörün başlığında port seçilir. Konsoldan: `mcu.serial_send {"text":
"3"}`.

### Alıştırma 40: Şemada Blue Pill (STM32F103)

Alıştırma 27'de Arduino Uno'yu devreye bağlamıştınız. Aynı şeyi STM32F103
taşıyan **Blue Pill** kartıyla yapın. Bu kez pinler **3,3 V** verir, analog
giriş ve PWM 12 bittir (4096 basamak).

1. **Dosya → Örnekler → Mikrodenetleyiciler → Blue Pill (STM32F103)…**
   devresini açın. U1 kartının programı dört iş yapar:
   * karttaki LED (**PC13**) yarım saniyede bir yanar ya da söner (TIM2
     kesmesi),
   * **S1** butonu (PB12, iç pull-up ile) basılıyken **LED1** (PB15) yanar
     (EXTI kesmesi),
   * **PA0**'daki gerilim ölçülür ve **LED2**'nin (PB6) parlaklığını PWM
     ile ayarlar (ADC1 ve TIM4),
   * saniyede beş kez ADC'nin verdiği sayı ve milivolt karşılığı seri porta
     yazılır (USART1, PA9).
   V1 kaynağı potansiyometrenin yerini tutar: PA0'a 1,65 V ± 1,55 V verir,
   bir turu 4 saniyedir.
2. Devre açılınca 20 ms'lik geçici durum analizi çalışır. **Osiloskop**
   sekmesinde `v(pwm)` kare dalgasını görürsünüz: 0 ile **3,11 V**
   arasında, frekansı **1953 Hz** (8 MHz / 4096).
3. **Şema** sekmesine dönün ve **F6** ile canlı simülasyonu başlatın. S1'i
   basılı tutun: LED1 yanar. U1'e tıklayınca **Seri monitör**'de `2048
   1650` ile başlayan satırlar akar.
4. **3,3 V sınırı.** V1'e tıklayın, **Genlik** değerini `3` yapın. PA0
   artık 4,65 V'a kadar çıkar. U1'e tıklayın: birkaç saniye içinde
   panelde kırmızı bir uyarı belirir, çünkü PA0 en çok 3,60 V'a dayanır.
   Gerçek kartta çip bozulabilirdi. **Ctrl+Z** ile geri alın; uyarı canlı
   simülasyon yeniden başlatılınca (**F6** iki kez) silinir.
5. **Mikrodenetleyici** sekmesini açın, çip olarak **STM32F103C8**'i seçin
   ve **U1 kartına yükle**'ye tıklayın. Şemadaki kart artık bu programı
   çalıştırır: yalnızca PC13'teki LED yanıp söner. **Ctrl+Z** eski programı
   geri getirir.

![Canlı simülasyon: S1 basılı, seri monitörde ADC değeri ve milivolt](../screenshots/desktop-tr-blue-pill-live.png)

![Osiloskopta PB6'daki PWM](../screenshots/desktop-tr-blue-pill-scope.png)

**Beklenen sonuçlar:**

| Ölçü | Değer |
|---|---|
| İlk seri satırlar | `2048 1650`, `2642 2128`, `3179 2561` |
| PB6 PWM frekansı ve görev oranı (PA0 = 1,65 V) | 1953 Hz, %50,0 |
| Pin yüksekken gerilim / LED akımı (330 Ω) | 3,11 V / 3,8 mA |
| PC13'ün iki değişimi arası | 0,5 s |

**Sorular:**

1. Karttaki LED program başlar başlamaz neden yanar? (LED, 3,3 V ile PC13
   arasındadır: pin **0** iken yanar, 1 iken söner. Arduino Uno'da tersidir.)
2. LED1'in akımı neden Uno'dakinin (8,7 mA) yarısından azdır? (Direnç aynı,
   330 Ω, ama gerilim 5 V yerine 3,3 V'tur. LED'in 1,9 V'u çıkınca dirence
   yaklaşık 2,9 V yerine 1,3 V kalır.)
3. 5 V ile çalışan bir sensörün çıkışını PA0'a bağlayabilir misiniz?
   (Hayır, araya gerilim bölücü koyun. Kimi pinler 5 V'a dayanır, örneğin
   PA8–PA12 ve PB6–PB15; analog girişler, PB5 ve PC13–PC15 dayanmaz.)

**Kendi devrenizde:** Kart parça kütüphanesinde **Mikrodenetleyiciler**
altındadır (arama: `blue pill` ya da `stm32`). **GND** pinini mutlaka
toprağa bağlayın. Kart USB'den beslenir; **5V** ve **3V3** pinleri
çıkıştır. Program yükleme düğmesi Mikrodenetleyici sekmesindeki çipe uyan
kartları gösterir: STM32 programı Arduino Uno'ya yüklenemez. Kartta
kullandığınız pinlere dışarıdan seri sinyal de bağlayabilirsiniz: iki Blue
Pill, birinin PA9'u ötekinin PA10'una bağlanarak konuşabilir. Konsoldan:
`mcu.flash {"ref": "U1", "source": "..."}`.

## 11. Komut konsolunu kullanmak

**Çıktı** panelinin en altındaki komut satırına (› işaretli) `komut {json}`
biçiminde yazılır, Enter ile çalıştırılır:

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
açıklamalarıyla listelenir. Hatalı komutlarda hatanın türü de (örneğin
"geçersiz parametre") nedeni de Türkçe gösterilir (Alıştırma 44).

### Hata ipuçları

Sık yapılan hatalarda kırmızı hata satırının altına sarı renkte Türkçe bir
**İpucu** satırı eklenir:

| Durum | İpucu ne söyler? |
|---|---|
| Şemada toprak (GND) yok | Toprak ekleyip devreye bağlayın |
| Bir pin boşta | Hangi pinin (örneğin R1.1) bağlanmadığını |
| Değer yazılmamış veya okunamıyor (`abc`) | Doğru yazım örnekleri: 4.7k, 100n, 2m |
| Paralel iki gerilim kaynağı, boşta kalan düğüm | Devrenin nerede çözülemediğini |
| Simülasyon kararlı sonuca ulaşamadı | Değerleri ve zaman adımını kontrol etmeyi |

![Hata ipucu](../screenshots/desktop-tr-hint.png)

### SPICE dosyalarıyla çalışmak

CircuitCraft, birçok devre simülatörünün okuduğu standart **SPICE netlist**
biçimini okur ve yazar. Masaüstünde **Farklı kaydet…** penceresinde `.cir`
(ya da `.sp`, `.net`) uzantılı bir ad yazarsanız devre SPICE netlist olarak
kaydedilir. **Aç…** ile böyle bir dosya açıldığında parçalar şemaya bir
ızgara düzeninde yerleştirilir ve dosyadaki analiz (örneğin `.tran`)
çalıştırılır. Tarayıcı sürümünde de **Aç…** ile `.cir` dosyası seçilebilir.
**Dosya → SPICE netlist…** penceresi aynı metni gösterir, kopyalar ve
kaydeder; sayfalar orada birer alt devredir (Alıştırma 36). Konsoldan:

```
document.export_spice {}
```

Desteklenen kartlar: R, C, L, V, I, D (`.model D`), E, G, F ve H (F ve H
şemada davranışsal kaynak olarak açılır), kondansatör ve bobinde `IC=...`, `.ic v(düğüm)=...`,
`.tran ... uic` ve `.options reltol=...`. Q (`.model NPN` / `PNP`) ve M
(`.model NMOS` / `PMOS`, seviye 1, 3, BSIM3v3 ve BSIM4) transistörleri, `.subckt` / `.ends`
alt devreleri ve `X` kartları (Alıştırma 13), `.param`, `PARAMS:` ve
`{ifade}` değerleri (Alıştırma 14), B kaynakları, `VALUE=` ve `POLY(n)`
kaynakları ile `.func` (Alıştırma 15) da okunur. Dosyadan açılan bir
netlistte `.include` ve `.lib dosya bölüm` kartları da okunur
(Alıştırma 16). `.dc` bir kaynağı, sıcaklığı (`temp`) ya da bir direnci
(`.dc R1 1k 10k 1k`) tarayabilir.

### Zaman adımı ve doğruluk

Geçici analizde (▶) sonuçlar en az bitiş zamanının binde biri aralıklarla
hesaplanır. Sinyal hızlı değiştiğinde, örneğin bir kaynağın kenarında ya da
bir diyot iletime geçerken, simülatör adımı kendiliğinden küçültür, sonra
yeniden büyütür. Böylece keskin köşeler de doğru çizilir ve imleçle yapılan
ölçümler doğru çıkar. Hata payını `reltol` belirler; varsayılan değer 1e-3'tür
(SPICE programlarındaki gibi). Daha doğru ama daha yavaş bir sonuç için
konsola şunu yazın:

```
sim.run_tran {"tstop": 0.005, "reltol": 1e-5}
```

Büyük devrelerde (100'den fazla bilinmeyen) seyrek matris çözücüsü
kendiliğinden devreye girer; yüzlerce parçalı devreler de hızlı çözülür.

## 12. Bilinen sınırlamalar (bu sürüm)

* Kablolar her zaman pinden pine gider: bir kablonun ortasından başka
  bir kablo çıkarmak (bağlantı noktası) henüz yok.
* Veri yolunun (Alıştırma 34) değerini osiloskopta onaltılık sayı olarak
  gösteren bir satır henüz yok; hatlar ayrı eğrilerdir. Veri yolunun ortasına
  başka bir veri yolu kablosu bağlanamaz: kablolar veri yolunun iki ucundan
  çıkar, dal için aynı hatları taşıyan ikinci bir veri yolu çizilir (aynı
  adlı hatlar zaten bağlıdır). Girişler yalnızca yatay ve dikey çizgilere
  kendiliğinden yerleşir.
* Linux'ta sistemin dosya penceresi için masaüstü portalı
  (xdg-desktop-portal, GNOME ve KDE'de hazır gelir) ya da `zenity` gerekir;
  ikisi de yoksa **Aç…** ve **Farklı kaydet…** dosya yolu kutusunu açar.
  Tarayıcıda indirme / dosya seçme kullanılır.
* Tarayıcı sürümünde MCP sunucusu (yapay zekâ ajanları) çalışmaz.
* Yazdırma sistemin PDF görüntüleyicisi üzerinden yapılır (Linux'ta
  `xdg-open`); program yazıcıyı doğrudan seçmez. Malzeme listesinde henüz
  üretici ve parça numarası sütunları yok.
* PCB'de parçalar yerleştirilir, yollar elle ya da otomatik çizilir,
  bakır dolgu eklenir ve Gerber / delik dosyaları yazılır (Alıştırma
  22–24). Kart iki katmanlıdır; iç katmanlar, kaplamasız delikler, freze
  yuvaları ve pick-and-place dosyası henüz yok. Kart şimdilik dikdörtgendir; parçalar
  90°'nin katlarıyla döner. Elle çizimde yol tıklanan noktalardan geçer,
  engelin etrafından kendisi dolaşmaz (bunu çift tıkla yönlendirme
  yapar). Bir yolu sürükleyerek değiştirmek, net sınıfları ve fark
  çiftleri henüz yok. Kütüphanede olmayan bir kılıf (örneğin QFN) henüz
  tanımlanamaz.
* Mikrodenetleyici sekmesinde ATmega328P'nin bütün komutları, G/Ç
  portları, dış ve pin değişim kesmeleri, üç zamanlayıcı (PWM ve giriş
  yakalama dâhil), seri port (USART, asenkron), ADC, EEPROM, watchdog
  ve uyku kipleri çalışır (Alıştırma 25–26). SPI, I2C (TWI), analog
  karşılaştırıcı, saat bölücü (CLKPR) ve programın kendi flash'ını
  yazması (SPM) henüz yok: bunlara bir değer yazan program "not yet
  supported" hatasıyla durur. Timer2'nin dış 32 kHz kristali, senkron
  USART ve AREF referansı da henüz yok. Arduino IDE'den gelen HEX
  dosyaları açılır, ama avr-gcc ile derlenmiş bir program henüz
  denenmedi (avr-gcc GPL lisanslı olduğu için projede çalıştırılmıyor).
  Seri porta gelen metin bayt bayt verilir; RX pinine bit bit sinyal
  vermek henüz yok. Boşta bırakılan analog giriş besleme geriliminin
  yarısını (2,5 V, ADC'de 512) okur; gerçek kartta boşta pin rastgele
  değerler okur.
* Şemadaki Arduino Uno (Alıştırma 27) geçici durum ve canlı
  simülasyonda programını çalıştırır; çalışma noktası, DC tarama ve AC
  analizinde sıfırlama (reset) hâlindedir, yani pinleri giriştir. VIN,
  RESET ve AREF pinleri yoktur; pinlerin 40 mA sınırı denetlenmez.
  D0'a (RXD) devreden gelen seri sinyal okunmaz: metin seri monitörden
  gönderilir. Uno içeren bir devre SPICE dosyasına aktarılamaz.
* Şemadaki Blue Pill (Alıştırma 40) için de çalışma noktası, DC, AC, gürültü
  ve SPICE sınırları aynıdır. RESET, VBAT, PB2, PA13 ve PA14 pinleri yoktur
  (son ikisi programlama pinleridir). PC13–PC15'in 3 mA sınırı denetlenmez;
  karttaki LED'in PC13'e yükü hesaba katılmaz. Bir pine dayanamayacağı
  gerilim gelince program uyarır ama çip bozulmaz. Boştaki analog giriş
  1,65 V okur. Program uyumadan 72 MHz'te çalışırsa canlı simülasyon gerçek
  zamandan yavaş ilerler.
* Diyot modeli IS, N, RS, CJO, VJ, M, FC, TT, XTI, EG, BV ve IBV
  parametrelerini destekler. Kırılma geriliminin sıcaklıkla değişimi (TCV)
  ve düşük akım kırılma bölgesi (IBVL, NBV) henüz yok.
* Gerçek op-amp (Alıştırma 28) bir makro modeldir: PSRR, CMRR, giriş
  gerilim aralığı, ikinci kutup ve sıcaklıkla kayma yoktur; türlerin
  değerleri tipiktir, üretici modeli değildir. Kılıftaki ikinci op-amp
  için ayrı bir parça koymak gerekir. SPICE dışa aktarmada op-amp'ın
  gürültüsü yazılamaz (dosyada not olarak kalır).
* Gürültü analizi (Alıştırma 30) MOSFET'te kanal ve 1/f gürültüsünü,
  dirençlerde yalnızca ısıl gürültüyü hesaplar. Bir devrede Arduino Uno
  ya da Blue Pill varsa gürültü analizi yapılmaz.
* Distorsiyon analizi (Alıştırma 41) tek frekanslı sinyaller içindir: iki
  tonlu ölçüm (intermodülasyon) ve `.disto` kartı henüz yok. THD için Monte
  Carlo bir ölçüm betiğiyle yapılır (`.four` ve `.meas four`, Alıştırma 42).
  Bir kart pininin akımı incelenemez. Yavaş oturan
  devrelerde (büyük kuplaj kondansatörleri) hesap uzun sürebilir (Alıştırma
  43). Yaklaşık %0,00001'den küçük THD
  değerleri hesap hatasından ayırt edilemez.
* Durdurulan bir simülasyon (Alıştırma 43) o ana kadarki eğriyi göstermez.
  Tarayıcı sürümünde hesap bitene kadar pencere yanıt vermez ve hesap
  durdurulamaz. Kartta otomatik yönlendirme de pencereyi bekletir.
* Ölçüm betiği (Alıştırma 42) SPICE dosyasına yazılmaz; `.meas` satırları
  yalnız okunur. Betikte `.step` yoktur (parametre taraması penceresi aynı işi
  yapar). Grafikte yalnız aynı türden son analizin eğrisi gösterilir.
* Hata açıklamaları arayüzde Türkçedir (Alıştırma 44); CSV ve PDF malzeme
  listesindeki kılıf açıklamaları ise İngilizce yazılır.
* Bipolar transistör Gummel-Poon modelidir (SPICE seviye 1). Taban
  (substrat) kapasitesi, alan çarpanı, RB'nin akımla değişimi (IRB, RBM)
  ve TF'nin gerilim/akım bağımlılığı (XTF, VTF, ITF) henüz yok.
* MOSFET modelleri SPICE seviye 1 (Shichman-Hodges), seviye 3 (kısa
  kanal, Alıştırma 19), BSIM3v3 (Alıştırma 31) ve BSIM4'tür (Alıştırma 33). Seviye 1 ve 3'te
  Meyer kapı kapasitesi kullanılır; bu ikisinde yan duvar jonksiyon
  kapasitesi (CJSW, PD/PS) ve NSUB'dan hesaplanan VTO/PHI henüz yok.
  Seviye 2, BSIM3 sürüm 3.0 ve BSIM-SOI da henüz yok. 3 uçlu
  NMOS/PMOS parçalarında gövde kaynağa bağlıdır; ayrı gövde için 4 uçlu
  parçaları kullanın (Alıştırma 18).
* Bir `.subckt` içinde başka bir `.subckt` tanımı henüz yok; bunu
  kullanan üretici modelleri henüz yüklenemez, hata mesajı desteklenmeyen
  kartı söyler. `.include` / `.lib` yalnızca dosyadan açılan netlistlerde
  çalışır (Alıştırma 16). `.step` kartı okunmaz
  (Alıştırma 17'deki parametre taramasını kullanın).
* Bir sayfanın blokları (Alıştırma 32) farklı değerler, anahtar konumları,
  ayak izleri ve kart programları alabilir (Alıştırma 35), ama aynı çizimi
  paylaşır: bir blokta fazladan bir parça ya da kablo olamaz. Bir değer
  yerine formül (örneğin `{2*C}`) yazılamaz; bunun için parametreli alt devre
  kullanın (Alıştırma 14). SPICE metniyle tanımlı bir alt devre bloğu sayfa
  olarak açılmaz; SPICE'a aktarılan sayfalar da geri açıldığında alt devre
  bloğu olur (Alıştırma 36). 256'dan fazla pini olan bir sayfa varsa netlist
  açılmış olarak yazılır.
* IPC-2581 dosyasında (Alıştırma 37) delik ve kalınlık toleransları 0
  yazılır, yüzey kaplaması ve maske rengi yazılmaz: program bunları
  bilmez, siparişte üreticiye ayrıca söyleyin. Malzeme listesinde üretici
  parça numarası da yoktur. IPC-2581 dosyası açılamaz, yalnızca yazılır.
* STM32F103'ün (Alıştırma 38 ve 39) SPI, I2C, DMA, USB, CAN ve watchdog
  birimleri henüz yok; bunları kullanan bir program hangisinin eksik
  olduğunu söyleyerek durur. ADC gürültüsüz ve hatasızdır. Çevrim sayıları beklemesiz bellek içindir: 72
  MHz'te gerçek çip flash bellek yüzünden biraz daha yavaştır (SysTick ve
  zamanlayıcılarla ölçülen süreler etkilenmez).
* Sıcaklık bütün devre için tektir; parça başına sıcaklık henüz yok.
* Anahtarlar ve butonlar canlı simülasyonda (F6) şemada tıklanarak,
  diğer analizlerde denetçideki **Kapalı** / **Basılı** parametresiyle
  değiştirilir. Röle kontaklarında zıplama, motorda mıknatıslanma
  doygunluğu ve fırça kaybı yoktur.
* Canlı simülasyonda LED'ler, lambalar, motorlar, sigortalar ve röleler
  durumlarını gösterir; yedi segmentli gösterge, potansiyometre ve
  ayarlanabilir kaynaklar henüz yok. Tarayıcı sürümünde canlı simülasyon
  bilgisayarın hızına bağlıdır.
* Simülatörün sonuçları ngspice ile karşılaştırılarak doğrulanır; yine de
  ödevlerde sonuçları elle hesapla karşılaştırmak iyi bir alışkanlıktır.

## Sözlük

| Türkçe | İngilizce (komutlarda) |
|---|---|
| Direnç | resistor |
| Kondansatör | capacitor |
| Bobin | inductor |
| Diyot | diode |
| LED (ışık yayan diyot) | led |
| İşlemsel yükselteç (op-amp) | opamp (ideal), opamp_real (beslemeli) |
| Yükselme hızı | slew rate (`sr`) |
| Çıkış sınırı (raya kalan gerilim) | output swing, headroom (`voh`, `vol`) |
| Ofset gerilimi | input offset voltage (`vos`) |
| Tolerans, verim | tolerance (`tol`), yield |
| Monte Carlo analizi | `sim.monte_carlo` |
| Gürültü analizi | noise analysis (`sim.run_noise`, `.noise`) |
| Distorsiyon analizi | distortion, Fourier analysis (`sim.run_fourier`, `.four`) |
| Temel bileşen, harmonik | fundamental, harmonic |
| Toplam harmonik distorsiyon | total harmonic distortion (`thd`) |
| Geçiş distorsiyonu | crossover distortion |
| Kırpılma | clipping |
| Ölçüm betiği | measurement script (`sim.measure`, `.meas`) |
| Aşım, yerleşme süresi | overshoot, settling time |
| Yükselme süresi, gecikme | rise time, delay |
| Köşe frekansı, faz payı | corner frequency, phase margin |
| Veri sayfası | data sheet |
| 1/f gürültüsü | flicker noise (`kf`, `af`, op-amp'ta `enc`) |
| Gerilim/akım kontrollü kaynak | vcvs (E) / vccs (G) |
| Gerilim kaynağı | voltage_source |
| Toprak | ground |
| Düğüm | net |
| Malzeme listesi | bill of materials, BOM (`design.bom`) |
| Baskı devre kartı | printed circuit board, PCB (`pcb.*`) |
| Ayak izi (kılıf) | footprint (`schematic.set_footprint`) |
| Bağlantı çizgileri | ratsnest |
| Serigrafi (beyaz baskı) | silkscreen |
| Bakır yol (iz) | trace (`pcb.route_trace`) |
| Via (katmanlar arası kaplamalı delik) | via (`pcb.add_via`) |
| Otomatik yönlendirme | autoroute (`pcb.autoroute`) |
| Tasarım kuralı denetimi | design rule check, DRC (`verify.drc`) |
| Kısa devre / aralık ihlali | short / clearance |
| Bakır dolgu (toprak alanı) | copper pour, ground plane (`pcb.add_pour`) |
| Isıl bağlantı (termal kollar) | thermal relief |
| Lehim maskesi | solder mask |
| Gerber dosyaları, delik dosyası | Gerber (RS-274X), Excellon drill (`pcb.export_fab`) |
| Kart dosyası (tek dosyada kart) | IPC-2581 (`pcb.export_ipc2581`) |
| Katman yığını | stackup |
| Lehim pastası | solder paste |
| Mikrodenetleyici | microcontroller, MCU (`mcu.*`) |
| Kayıt | register |
| Çevrim (saat tıkı) | clock cycle |
| Kesme | interrupt (INT0, `reti`) |
| Vektör tablosu | vector table |
| Bekleme durumu (flash) | wait state (`FLASH_ACR`) |
| Yığın, yığın işaretçisi | stack, stack pointer (SP) |
| Derlemek (assembly → makine kodu) | assemble (`mcu.assemble`) |
| Antet (başlık bloğu) | title block |
| Güç sembolü | power port (`kind`: `power_port`, değer = net adı) |
| Veri yolu | bus (`kind`: `bus`, değer = hatları: `D[0..7]`) |
| Veri yolu girişi | bus entry (`kind`: `bus_entry`, değer = hattın adı) |
| Net etiketi | net label (`kind`: `net_label`, değer = net adı) |
| Çalışma noktası | operating point (`sim.run_op`) |
| Geçici durum analizi | transient (`sim.run_tran`) |
| DC tarama | DC sweep (`sim.run_dc`) |
| Sıcaklık | temperature (`temp`, °C) |
| Sıcaklık katsayısı | temperature coefficient (`tc1`, `tc2`) |
| Seri direnç (diyot) | series resistance (`rs`) |
| Jonksiyon kapasitesi | junction capacitance (`cjo`, `vj`, `m`, `fc`) |
| Geçiş süresi | transit time (`tt`) |
| Ters toparlanma | reverse recovery |
| Zener diyot | zener (`kind`: `zener`) |
| Kırılma gerilimi / akımı | breakdown voltage / current (`bv`, `ibv`) |
| Bipolar transistör (NPN / PNP) | bipolar transistor (`kind`: `npn`, `pnp`) |
| Kolektör / baz / emetör | collector / base / emitter (pinler `C`, `B`, `E`) |
| Akım kazancı (β) | forward beta (`bf`) |
| Early gerilimi | Early voltage (`vaf`) |
| Doyum (transistörde) | saturation |
| Uç akımları (transistör) | `ic(q1)`, `ib(q1)`, `ie(q1)`: uca giren akım |
| MOSFET (NMOS / PMOS) | `kind`: `nmos`, `pmos` |
| Akaç / kapı / kaynak | drain / gate / source (pinler `D`, `G`, `S`) |
| Eşik gerilimi | threshold voltage (`vto`) |
| Kanal genişliği / uzunluğu | channel width / length (`w`, `l`) |
| Akaç akımı | `id(m1)`: akaca giren akım |
| Model kartı (üreticinin) | model card (`schematic.define_mosfet_model`, `.model … LEVEL=49`) |
| Kaçak akım | leakage, off-state current (kapı gerilimi 0 iken `id(m1)`) |
| Parmak (transistörde) | finger (`nf`) |
| Hız doyması | velocity saturation (`vmax`, BSIM3'te `VSAT`) |
| Evirici | inverter |
| Alt devre | subcircuit (`kind`: `subcircuit`, `.subckt`) |
| Makro model | macro model |
| Hiyerarşik şema, sayfa | hierarchical schematic, sheet (`schematic.add_sheet`) |
| Sayfa bloğu, sayfa ucu | sheet block (`kind`: `sheet`), sheet port (`sheet_port`) |
| Bloğun kendi değeri | own value of a block (`schematic.list_own_values`) |
| Bant genişliği | bandwidth (−3 dB frekansı) |
| Kazanç-bant genişliği çarpımı | gain-bandwidth product (GBW) |
| Parametre (model, alt devre) | parameter (`.param`, `PARAMS:`, `params`) |
| İfade | expression (`{r*2}`, `'1/(2*pi*f)'`) |
| Köşe frekansı | corner frequency (örnekte `fc`) |
| Davranışsal kaynak | behavioural source (`B1 ... V=` / `I=`) |
| Kullanıcı fonksiyonu | user function (`.func`) |
| Polinom kaynak | polynomial source (`POLY(n)`) |
| Taşıyıcı / modülasyon / zarf | carrier / modulation / envelope |
| Akım (cihaz üzerinden) | `i(r1)`, `i(d1)`: 1. uçtan 2. uca (diyotta anottan katoda) |
| AC analizi | AC analysis (`sim.run_ac`) |
