# <img src="assets/icon/millwise.svg" width="48" alt="" align="center"> Millwise

**English:** [README.md](README.md) · **Zmiany:** [CHANGELOG.md](CHANGELOG.md) · **Dla programistów:** [DEVELOPMENT.md](DEVELOPMENT.md)

> **W ciągłym rozwoju.** Millwise (wersja 0.9.6) stale się rozwija i często
> się zmienia. Większość możliwości jest sprawdzona na prawdziwej frezarce ze
> sterownikiem FluidNC: detale wychodzą w wymiarze, a łączenie, ruch ręczny,
> bazowanie, sonda Z i wykonywanie programów działają. Na maszynie zostały
> jeszcze do sprawdzenia obróbka 3D i LinuxCNC. Jak przy każdym programie
> CAM — przed uruchomieniem obejrzyj ścieżki i G-code. Uwagi i pomysły
> chętnie przyjmujemy w zgłoszeniach (Issues).

Millwise to darmowy program CAM dla 3-osiowych frezarek CNC. Z rysunków DXF,
modeli STL i zdjęć (jako płaskorzeźby) tworzy ścieżki narzędzia i zapisuje
G-code dla **GRBL / FluidNC** oraz **LinuxCNC**. Jest napisany w Rust i działa
na Linuksie (wersji dla Windows na razie nie planujemy). Interfejs jest po
polsku i po angielsku.

**Strona i instrukcja obsługi z obrazkami:** https://cyryllo.github.io/millwise/pl/

![Główne okno Millwise](docs/screenshot.png)

## Co potrafi (0.9.6)

- **Import DXF:** linie, łuki, okręgi, polilinie z łukami, splajny, elipsy i
  bloki; luźne elementy są łączone w kontury, cale przeliczane na milimetry.
- **Operacje:** wybierasz narzędzie i operację na pasku po lewej, potem
  klikasz krzywe w widoku 2D. Kolejność obróbki zmieniasz, przeciągając
  operacje na liście; jednym kliknięciem ustawisz operacje tym samym frezem
  po sobie, żeby było mniej zmian narzędzia.
  - **Profil** zewnętrzny / wewnętrzny, z mostkami, rampą albo wejściem po
    łuku, naddatkiem i przejściem wykańczającym (z własnym posuwem).
  - **Kieszeń** offsetowa, zygzak albo HSM (stałe opasanie freza: spirala
    na otwartym, pętle trochoidalne w wąskich miejscach, nigdy pełną
    szerokością), z wyspami i przejściem wykańczającym.
  - **Uszka w narożnikach** profili wewnętrznych i kieszeni — kwadratowe
    elementy wchodzą do końca.
  - **Wiercenie:** pojedyncze, z wycofaniem albo frezowanie otworu po helisie.
  - **Grawer** po linii, z lewej albo z prawej strony linii, z rampą — także
    po powierzchni modelu 3D (łukowata deska, kopuła, płaskorzeźba).
  - **V-carving:** frez V, głębokość wynika z szerokości kształtu.
- **Obróbka 3D modeli STL:** model w półfabrykacie (jednostki, skala,
  obroty o 90°, naddatek nad modelem), z własną zakładką „Model 3D”.
  - **Zgrubna** warstwami Z wokół modelu, z dodatkowymi warstwami nad
    płaskimi miejscami, także HSM (stałe opasanie) i **resztki** tylko tam,
    gdzie większy frez się nie zmieścił.
  - **Wykańczająca** równoległa, warstwicowa (stałe wysokości — strome
    ściany), **łączona** (warstwice na stromym, równoległa na łagodnym),
    **spiralna**, **promieniowa** albo **o stałym grzbiecie** (przejścia w
    stałej odległości po powierzchni), z ograniczeniem do zakresu nachylenia
    (np. tylko płaskie miejsca), **ołówkowa** wzdłuż wklęsłych narożników i
    dolin oraz **resztki** tylko tam, gdzie większy frez nie sięgnął.
  - **Wycięcie** po sylwetce modelu z mostkami; sylwetka i obrys na dowolnej
    wysokości także jako krzywe do operacji 2D.
  - Obróbka 3D na stronie B w projektach dwustronnych (spód modelu).
  - Ostrzeżenia o podcięciach i o ocieraniu chwytu freza o model; ścieżki
    3D liczą się w tle.
- **Kształt 3D z krzywych:** zaznaczone zamknięte krzywe (napis, logo)
  stają się wypukłym modelem — z krawędzią płaską, zaokrągloną, skośną albo
  kopułą, albo wklęsłym.
- **Płaskorzeźba ze zdjęcia:** otwórz obraz JPG, PNG albo BMP, a powstanie
  z niego model 3D — jasne miejsca wyżej, ciemne niżej (albo odwrotnie), z
  szerokością, głębokością, podstawą, wygładzaniem i dokładnością siatki.
  Obrabiany jak model STL.
- **Napisy** zamieniane na krzywe (wbudowane czcionki albo dowolny plik
  .ttf / .otf).
- **Automatyzacja:** operacje dla wszystkich wolnych krzywych według warstw,
  uszka, mostki według obwodu i kolejność według narzędzi jednym krokiem.
- **Obróbka dwustronna** z otworami na kołki ustalające i odbitą stroną B.
- **Edycja:** przesuń, obróć, odbij, skaluj, wyrównaj, szyk, wytnij / kopiuj /
  wklej, zmierz; zero programu w rogu półfabrykatu, w jego środku albo we wskazanym
  punkcie. **Cofanie i ponawianie** z paskiem historii: jedna ikona na
  czynność, kliknięcie wraca do niej.
- **Kilka plików w jednym projekcie:** do bieżącego projektu można dodać
  kolejne rysunki DXF i inne projekty (z ich operacjami); lista elementów
  pokazuje, z czego składa się projekt.
- **Biblioteka narzędzi** wspólna dla wszystkich projektów, z graficznym
  wyborem rodzaju freza (płaski, kulowy, kulowy stożkowy, z promieniem
  naroża, V, grawerski, wiertło), parametrami skrawania dla materiałów
  (drewno, MDF, aluminium, plexi) i zestawem podstawowym: frezy płaskie,
  kulowe i V oraz wiertła 3, 4 i 6 mm; narzędzia pogrupowane według rodzaju.
  Narzędzie może mieć długość całkowitą i wysięg z oprawki: operacja głębsza
  niż wysięg dostaje ostrzeżenie, że nakrętka (ER11–ER25, Kress / AMB albo
  własna, ustawiana przy maszynie) może uderzyć w materiał.
- **Maszyny** z rysunkiem rodzaju maszyny: pole robocze, narożnik bazowania, sterownik, posuwy maksymalne
  i szybkie, wrzeciono, zmiana narzędzia (pauza M0, M6 albo osobne pliki),
  chłodzenie, własny początek i koniec programu. Operacje są sprawdzane
  względem maszyny; widok 2D pokazuje pole robocze od zera programu i
  czerwieni je, gdy ścieżka wychodzi poza nie.
- **Sterowanie maszyną (GRBL / FluidNC przez USB, domyślnie wyłączone):**
  włączane w Plik → Ustawienia programu… → Moduły. Zakładka Sterowanie łączy
  maszynę kablem USB i ma ruch ręczny (krokami albo ciągły, póki trzymasz
  przycisk), zero z cofnięciem, bazowanie, odblokowanie po alarmie, sondę Z z
  płytką (ustawienia przy maszynie, szybki dojazd nad płytkę przy zmianie
  narzędzia), wrzeciono, chłodzenie i korekty. Wykonuje program z projektu albo z
  pliku: lista kontrolna przed startem, wstrzymanie, stop, pauza na ręczną
  zmianę narzędzia, start od operacji albo linii, objazd obrysu, sprawdzenie
  w sterowniku, makra (własny G-code na dużych przyciskach z ikoną). Widok pola
  roboczego z góry albo 3D z programem i narzędziem. Duże przyciski pod
  ekran dotykowy. Maszyną steruje osobny proces, więc w trakcie pracy
  przygotujesz następny projekt, a maszyna dokończy program nawet po
  zamknięciu okna. **Obrabiaj** obok eksportu G-code otwiera ją z bieżącym
  projektem.
- **Symulacja 3D** usuwania materiału: odtwarzanie, przewijanie, postęp
  operacji, wykrywanie ruchów szybkich w materiale — liczona przez kartę
  graficzną (płynnie przy każdej wielkości programu) albo, przy słabej
  grafice, przez procesor na dokładnej bryle. Widok „Ścieżki” pokazuje model
  docelowy i aktualnie frezowaną warstwę.
- **Projekty** (`.millwise`) zapisują rysunek, półfabrykat, operacje i kopie
  użytych narzędzi.

![Symulacja](docs/screenshot-simulation.png)

![Model 3D i symulacja](docs/screenshot-3d.png)

## Plany

Nesting detali 2D na płycie, sprawdzanie aktualizacji i próby
G-code na kolejnych maszynach. Szczegóły w
[TODO.md](TODO.md) i w CHANGELOG.

## Pobieranie (Linux)

Millwise działa na Debianie 12 / 13, Ubuntu 22.04 lub nowszym i innych
dystrybucjach z tego okresu (x86_64).

### Instalacja z repozytorium (Debian, Ubuntu i pochodne)

    curl -fsSLo /tmp/cyryllo-archive-keyring.deb https://deb.cyryllo.pl/cyryllo-archive-keyring.deb
    sudo apt install /tmp/cyryllo-archive-keyring.deb
    sudo apt update && sudo apt install millwise

Kolejne wersje przychodzą ze zwykłą aktualizacją systemu. Pozostałe programy: https://deb.cyryllo.pl

### AppImage albo plik .deb

Na stronie [Releases](https://github.com/cyryllo/millwise/releases) jest
**AppImage** (jeden plik, bez instalacji) i paczka **.deb**
(`sudo apt install ./millwise_…_amd64.deb`).

```sh
chmod +x Millwise-0.9.6-x86_64.AppImage
./Millwise-0.9.6-x86_64.AppImage
```

Na kartach NVIDIA i wtedy, gdy domyślna grafika nie otwiera okna, Millwise sam
wybiera OpenGL. Jeśli okno mimo to się nie otwiera, uruchom program z opcją
`--gl`.

## Budowanie ze źródeł

Potrzebny jest aktualny stabilny Rust (testowane na 1.99):

```sh
git clone https://github.com/cyryllo/millwise.git
cd millwise
cargo run --release -p millwise -- samples/demo.millwise
```

Na Linuksie `packaging/linux/install-local.sh` instaluje zbudowany program,
ikonę i skrót w menu dla bieżącego użytkownika. AppImage można zbudować
skryptem `packaging/linux/build-appimage-docker.sh` (potrzebny Docker, szczegóły
w [DEVELOPMENT.md](DEVELOPMENT.md)).

## Licencja

Copyright © 2026 Cyryl Sochacki.

Millwise jest wolnym oprogramowaniem na licencji **GNU GPL v3 lub
późniejszej** (`GPL-3.0-or-later`, plik [LICENSE](LICENSE)). Możesz go używać
(także komercyjnie), zmieniać i rozpowszechniać, pod warunkiem że zmienione
wersje udostępniasz na tej samej licencji razem z kodem źródłowym.

Program jest dostarczany **bez jakiejkolwiek gwarancji**. G-code zawsze
sprawdzaj przed uruchomieniem na maszynie.

Użyte biblioteki zachowują własne, liberalne licencje — lista w
[THIRD-PARTY.md](THIRD-PARTY.md).
