# TODO

Lista tego, co jest jeszcze w planie, w kolejności. Szczegóły techniczne
większych etapów są w [ROADMAP.md](ROADMAP.md). Zrobione punkty usuwamy — co
weszło do programu, jest w [CHANGELOG.md](CHANGELOG.md) i w historii gita.

## 1. Wydania

- [ ] Kolejna wersja z poprawkami frezowania 2D.
- [ ] G-code na prawdziwej maszynie: pierwsze próby (2026-11-14) na frezarce
      użytkownika ze sterownikiem FluidNC (G-code zgodny z GRBL) — przygotowane
      rysunki i wygenerowane G-code działają dobrze. 2026-12-12: wymiary
      wyciętych detali się zgadzają; moduł sterowania sprawdzony na tej
      maszynie (połączenie, ruch ręczny, bazowanie, sonda Z, wykonanie
      programu). Zostaje:
  - [ ] obróbka 3D na prawdziwej maszynie (próby na piance — czekamy na
        materiał),
  - [ ] LinuxCNC (inny wariant G-code: nagłówek %, G64, M6 z G43),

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

**Sterowanie maszyną**

- [ ] Sonda XYZ (narożna): płytka przykładana do narożnika materiału, pomiar
      Z z góry, potem X i Y o boki płytki; zero XYZ w narożniku z
      uwzględnieniem grubości ścianek płytki i średnicy narzędzia. Wybór
      narożnika (lewy przód itd.), wymiary płytki zapisane z maszyną, jak
      grubość płytki sondy Z.
- [ ] Oprawki z uchwytem (nakrętką) dla wrzecion (pomysł użytkownika,
      2026-12-12): oprawka jest dużo szersza i grubsza niż frez, więc przy
      głębszym frezowaniu — także 2.5D: głębokie kieszenie, profile przy
      ścianach, duże pochylenia — może zahaczyć o materiał nad frezem, gdy
      wysięg narzędzia jest za krótki. Do zrobienia: wymiary oprawki
      (średnica, wysokość nakrętki / stożka, np. ER11, ER16, ER20) zapisane
      przy maszynie albo wrzecionie, wysięg narzędzia z oprawki; sprawdzanie
      kolizji oprawki z półfabrykatem w operacjach 2.5D i z modelem w 3D
      (dziś sprawdzany jest tylko chwyt narzędzia w 3D) — ostrzeżenie przy
      operacji z głębokością, na której oprawka dotknęłaby materiału, i
      widok oprawki w symulacji.


**Paczki i program**

- [ ] Sprawdzanie aktualizacji.
