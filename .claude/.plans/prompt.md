Zrealizuj plan, faza **F4 (zmiana nazwy, autostart i instalator)** z `.claude/.plans/Tauri — plan migracji.md`.

**Stan:** gałąź `refactor/tauri`, zrobione, zacommitowane i wypchnięte F0–F3 (F3 = `3c26a16`, test ręczny zaliczony 2026-12-17). F2.5 (analiza mpv) zrobiona — wdrożenie mpv dopiero po merge'u. Kolejność ustalona z użytkownikiem: F4 → F5 (bez testu równoległego, decyzja 2026-12-16) → merge na `main` → mpv.

**Zanim zaczniesz, przeczytaj w planie:** §0.3 (praca z nowicjuszem w Rust), D7, D10, D11, D12, całe F4 i F5 oraz w §5 punkt „Zmiana nazwy i identyfikatora — przed F4”.

**Do F4:**
1. **Pkt 0 — zmiana nazwy i identyfikatora najpierw.** Nazwy produktu jeszcze nie ma: zanim cokolwiek zmienisz, zapytaj mnie o `productName`, identyfikator (`me.skic.<nazwa>`, bez myślników — D11), nazwę exe i czy zmieniamy nazwę repo. Zakres zmian wg §5 (`tauri.conf.json`, `tauri.dev.conf.json` z `.dev`, `Cargo.toml` → exe, teksty w UI/trayu — tooltip już bierze nazwę z `productName`, CLAUDE.md, plan, skill `github-release`, `build.md`). Uwzględnij też nazwę procesu w wykrywaniu starej wersji (D12 — tam jest nazwa exe wersji C#, ona się nie zmienia) i bezpiecznik D7 (porównuje identyfikator z `.dev`).
2. **Katalog dev się przeniesie** (nowy identyfikator `….dev` = nowe katalogi `%APPDATA%` / `%LOCALAPPDATA%`). Baza dev jest **na stałe kopią prawdziwej historii** (`%LOCALAPPDATA%\me.skic.vlctracker.dev\tracker.db`, obok `tracker-f2-test.db`) — po zmianie przenieś `settings.json` dev (ma hasło VLC — nie wypisuj go) i obie bazy do nowych katalogów, logi mogą zostać. Stare katalogi usuń dopiero po moim potwierdzeniu.
3. Potem pkt 1–4 F4: autostart (`tauri-plugin-autostart`, włączany przy pierwszym starcie release, flaga w pliku stanu), bundle tylko NSIS `currentUser`, nazwa artefaktu potwierdzona po pierwszym buildzie, rozmiar instalatora zapisany w `build.md`, `build.md` i skill `github-release` pod Tauri (krok checklisty D12 „odinstaluj wersję Inno”).
4. Zasady stałe: **prawdziwej bazy na `G:\MyStuff\VlcTracker\tracker.db` nie ruszamy** (wersja C# dalej na niej działa aż do F5); każda nowa zależność nazwana i uzasadniona; nie commituj bez pytania; raport kończy „Nowe w Rust”.
5. **Test ręczny na końcu:** zbudowany instalator NSIS — opisz mi krok po kroku, co zrobić. Instalacja release **nie może** podpiąć się pod prawdziwą bazę przed F5 — release bez `dbPath` dostanie pustą bazę domyślną w swoim katalogu; sprawdź i powiedz, jak po teście posprzątać (odinstalowanie, katalogi danych, wpis autostartu w `HKCU\…\Run`), żeby F5 zaczynało od czystego stanu. Wersja C# zostaje zainstalowana do F5.

Uwagi do UI zbieram w §5 „Dopracowanie UI — po merge'u” — nie realizujemy ich w F4.
