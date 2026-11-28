# TODO

Lista tego, co jest jeszcze w planie, w kolejności. Szczegóły techniczne
większych etapów są w [ROADMAP.md](ROADMAP.md). Zrobione punkty usuwamy — co
weszło do programu, jest w [CHANGELOG.md](CHANGELOG.md) i w historii gita.

## 1. Wydania

- [ ] Kolejna wersja z poprawkami frezowania 2D.
- [ ] G-code na prawdziwej maszynie: pierwsze próby (2026-11-14) na frezarce
      użytkownika ze sterownikiem FluidNC (G-code zgodny z GRBL) — przygotowane
      rysunki i wygenerowane G-code działają dobrze. Zostaje:
  - [ ] zmierzyć wymiary wyciętych detali (profil zewn./wewn., kieszeń,
        otwory, naddatek, przejście wykańczające),
  - [ ] LinuxCNC (inny wariant G-code: nagłówek %, G64, M6 z G43),
  - [ ] klasyczny GRBL (ten sam G-code co FluidNC — wystarczy jedna próba),
  - [ ] potem złagodzić ostrzeżenie w README i w opisach wydań.

## 2. STL i obróbka 3D

Jest: model STL w półfabrykacie (zakładka „Model 3D”), krzywe z modelu,
zgrubna warstwami Z (też HSM i resztki po większym narzędziu), wykańczająca
równoległa, warstwicowa, łączona, spiralna, promieniowa (z zakresem
nachylenia), o stałym grzbiecie i ołówkowa, grawer po powierzchni modelu,
ostrzeżenie o ocieraniu chwytu, obróbka 3D na stronie B, wycięcie po
sylwetce, frezy kulowe stożkowe, płaskorzeźba ze zdjęcia, kształt 3D z
krzywych 2D, symulacja na GPU i „Ścieżki”. W projekcie jest zawsze jeden model
3D (decyzja: tak najprościej); kilka elementów — tylko w 2D. Szczegóły w
[ROADMAP.md](ROADMAP.md).

**Poprawki**

- [ ] Wejście po rampie w bardzo małym obszarze (np. okno 12 × 12 frezem
      3 mm w zgrubnej 3D): rampa idzie po pętli ułamka milimetra — tysiące
      linii G-code i praktycznie wjazd w miejscu. Dać wtedy helisę o
      rozsądnym promieniu albo krótką rampę tam i z powrotem.

## 3. Pomysły na dalej

**Frezowanie 2D**

- [ ] **Nesting**: automatyczne układanie detali z rysunków 2D na płycie,
      jak najciaśniej, żeby zostało jak najmniej odpadu. Odstęp między
      detalami (co najmniej średnica freza), obroty (o 90° albo dowolne),
      kilka sztuk tego samego detalu, otwory i wnęki wewnątrz większych
      detali. Operacje idą razem z detalami; gdy nie mieszczą się na jednej
      płycie — kolejne płyty. Na bibliotece
      [jagua-rs](https://github.com/JeroenGar/jagua-rs) (Rust, MPL-2.0 —
      zgodna z GPL; układanie nieregularnych kształtów, też na arkuszach o
      stałym rozmiarze); przed startem sprawdzić licencje i użycie jako
      biblioteki.

**Paczki i program**

- [ ] **Paczka .deb budowana na GitHubie przy wydaniu** — w tym samym
      workflow co AppImage (`.github/workflows/release.yml`), dołączana do
      wydania obok AppImage. Program potrzebuje tylko glibc (libc, libm,
      libgcc_s); grafika (Vulkan / OpenGL) i okna (X11 / Wayland) są
      ładowane w trakcie działania — jako zalecane zależności (Recommends).
      Do paczki: program, plik `.desktop`, ikony, metadane AppStream, licencja.
      Do ustalenia: adres w polu „Maintainer”.
- [ ] Sprawdzanie aktualizacji.
