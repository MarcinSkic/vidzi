# Własny format tekstu na Discordzie: surowe dane i szablon (#37)

Regex rozbiera nazwę pliku na części, szablon Jinja składa z nich obie linie. Scrobble zapisuje surowe dane, nigdy gotowy tekst.
> Zaakceptowany 2026-12-31. Gałąź: `feat/discord-templates`.

## Decyzje (2026-12-31)
1. **Biblioteka: `minijinja` 3.1** (składnia Jinja2). Sprawdziłem ją próbą poza repo: przy ustawieniach z planu nie dociąga żadnych innych crate'ów, zgłasza brak wartości jako błąd i ma limit pracy szablonu.
2. **Bez osobnej listy zamian.** Słownik w szablonie wystarcza: `{{ {'OP': 'Opening', 'ED': 'Ending'}[type] or type }}`. W oknie będzie to gotowy szablon do wstawienia, więc nie trzeba go pisać z pamięci.
3. **Wybór „File name / Title / AniList / Per file” znika** i zostaje jako gotowe szablony. Wpis AniList staje się opcjonalną częścią folderu.
4. **Scrobble zapisuje też ID wpisu AniList** (liczba z linku), obok jego tytułu. Issue tego nie wymaga, ale #38 może go potrzebować, a później nie da się go pewnie odtworzyć.
5. **Numer odcinka nie trafia do bazy.** Jest liczony z nazwy pliku aktualnym regexem folderu, tak jak nazwane grupy, więc poprawka regexa działa od razu i wstecz, a #46 staje się zbędne. Koszt dla #38: baza nie posortuje historii po numerze, a plik przeniesiony poza foldery z listy nie ma regexa, więc i numeru.

## Zachowanie
- **Pola:** `file` (nazwa bez rozszerzenia), `title` (tytuł z pliku), `anilist`, `index` (liczba) i nazwane grupy z regexa (tekst). Puste wartości liczą się jako brak.
- **Alternatywy:** `{{ anilist or file }}`. Błąd jest dopiero wtedy, gdy brakuje wszystkich.
- **Brak wartości lub inny błąd szablonu:** w linii 1 nie pokazujemy nic, w linii 2 znika tylko ona. Pusta linia 2 = brak drugiej linii.
- **Część opcjonalna:** `{{ type }} {{ number or '' }}`. Bez `or ''` plik `… OP` (bez cyfry) straciłby całą drugą linię.
- **Przesunięcie numeru** działa bez dodatkowego kodu: `{{ index - 12 }}`. Grupy są tekstem, więc tam trzeba `{{ number|int - 12 }}`.
- **`index`** to pole z regexa jak pozostałe, tylko zamieniane na liczbę: grupa nazwana `index`, a gdy jej nie ma, pierwsza **nienazwana**, która coś złapała (nadal do 4 cyfr). Dzięki temu domyślny regex działa bez zmian, a `type` nie jest brany za numer.
- **Plik z własnym wpisem** używa szablonu folderu; jego tytuł i okładka zastępują te z folderu. Okładka jest zawsze, gdy plik lub folder ma wpis z okładką.
- **Prywatność bez zmian:** tylko pliki z folderów na liście, decyduje najgłębszy folder, `file` pochodzi ze sprawdzonej ścieżki. Gdy `title` może dotyczyć innego pliku, liczy się jako brak.
- VLC podaje tytuł z opóźnieniem, więc `{{ title or file }}` może przez chwilę pokazać nazwę pliku.

## Faza 1: Rust, regex i szablon (czysta logika)
1. `Cargo.toml`: `minijinja = { version = "3.1", default-features = false, features = ["builtins", "fuel"] }` z komentarzem, po co.
2. `discord/episode.rs` → `discord/name_parts.rs`: `NamePattern::parse(name) -> NameParts { index: Option<u32>, groups: BTreeMap<String, String> }`. `EpisodeFinder` → `NameParser`, nadal pamięta ostatni regex. Grupy `file`, `title` i `anilist` są zabronione (nowy błąd).
3. Nowy `discord/template.rs`: `Fields` (wszystkie dane jednego pliku) i `Renderer` z jednym `Environment`.
   - `UndefinedBehavior::SemiStrict` (`Strict` odrzuca także `a or b`) i limit `set_fuel(10_000)`.
   - Brakujących pól nie wstawiamy wcale: wartość `none` wypisałaby się jako „None”.
   - `render(template, &fields) -> Option<String>`; długość dalej pilnuje `fit_text`.
4. `template::check(template, nazwy_grup)` przed zapisem: składnia, nieznane pola (`undeclared_variables` bez funkcji wbudowanych) i próba na przykładowych danych, która wykrywa nieznane filtry i odejmowanie od tekstu. Bez tego literówka `{{ anlist or file }}` po cichu dawałaby nazwę pliku.
5. Testy: alternatywy, braki, słownik z wartością spoza niego, `OP` bez cyfry, przesunięcie, znaki `&` i `<` bez zmian, szablon w nieskończonej pracy, wszystkie dotychczasowe przypadki domyślnego regexa.

## Faza 2: Rust, baza i Discord
1. Migracja v6 w `db/mod.rs`:
   - `scrobbles`: nowe kolumny `anilist_id INTEGER`, `anilist_title TEXT`. Bez klucza obcego: jego naruszenie kazałoby `WriteQueue` porzucić scrobble.
   - `discord_folders` od nowa: `path`, `anilist_id`, `name_regex` (NULL = domyślny, pusty = brak), `line1` (niepusta), `line2` (NULL = brak). `shown_text` znika.
2. Przeniesienie ustawień, żeby Discord pokazywał to samo co dziś:
   - `file_name` → `{{ anilist or file }}`, `title` → `{{ anilist or title }}`, `per_file` → `{{ anilist }}`; bez drugiej linii.
   - `anilist` → `{{ anilist }}` i `Episode {{ index }}`.
   - W pierwszych trzech trybach folder traci zapamiętany, nieużywany wpis; inaczej nagle by się pokazał. Sam wpis zostaje w `anilist_entries`.
   - Jedyna różnica: plik z własnym wpisem w folderze `anilist` dostanie też numer odcinka, jeśli regex go znajdzie.
3. `db/discord.rs`: `DiscordFolder { path, anilist, name_regex, line1, line2 }`, bez `ShownText`. Jedno `set_folder(path, FolderForm)` zamiast `set_folder_text` i `set_folder_anilist`: sprawdza wszystko, potem zapisuje w jednej transakcji. Nowy folder zaczyna od `{{ anilist or file }}`.
4. `presence.rs`: jedna funkcja zbiera `Fields` dla ścieżki i konfiguracji, `presence_content` tylko renderuje. Używają jej też podgląd i zapis scrobbla.
5. Surowe dane w scrobblu:
   - `WriteQueue::fill_anilist(...)` uzupełnia czekające `Insert`; `service.rs` woła je przed każdym zapisem, także przy zamykaniu. Silnik dalej nic nie wie o Discordzie.
   - Dane pochodzą z `DiscordState`, także przy wyłączonym Discordzie. Tylko dla pliku z folderu na liście, którego nazwa zgadza się ze ścieżką.
   - `Scrobble`, `insert`, `insert_or_set_duration`, `describe` i `read_scrobble` dostają nowe pola. `ScrobbleModel` bez zmian, bo okno pokaże je dopiero w #38.
6. `preview.rs`: `preview(folder, FolderForm)` zwraca osobno błąd regexa, linii 1 i linii 2 oraz listę plików z `name`, `index`, `line1`, `line2`. Uwzględnia własne wpisy plików. Tytułu z pliku nie zna, więc wstawia `‹title›`.
7. `commands.rs`: `set_discord_folder(path, form)` i `preview_discord_folder(path, form)` zastępują `set_discord_folder_text`, `set_discord_folder_anilist` i podgląd odcinków.
8. Testy: migracja z v5 dla każdego trybu, w tym z zapamiętanym wpisem; własny wpis pliku; najgłębszy folder; niezgodny tytuł; dane w scrobblu przy ponawianym zapisie i przy zamykaniu.

## Faza 3: okno (po fazie 2, wspólny kontrakt)
1. `types/discord.ts`, `services/tauri.ts`, `stores/discord.ts`: nowe schematy Zod i dwie nowe akcje zamiast starych.
2. `DiscordFolderRow.vue`: zamiast przełącznika okładka i tytuł wpisu (jeśli jest), oba szablony i „Edit”.
3. `DiscordAnilistForm.vue` → `DiscordFolderForm.vue`: wpis AniList (opcjonalny, z „Remove entry”), regex, „First line”, „Second line”.
   - Gotowe szablony: „File name”, „Title”, „AniList + episode”, „AniList or nothing”, „Opening / Ending” (ten ustawia też regex).
   - Pod polami lista dostępnych pól, razem z grupami z regexa, i link do składni MiniJinja.
4. `AnilistForm.vue` i `useAnilistForm.ts`: możliwość zapisu bez wpisu, tylko dla folderu. Formularz pliku nadal go wymaga.
5. `useEpisodePreview.ts` → `useFolderPreview.ts`: podgląd po przerwie w pisaniu dla wszystkich pól, błąd przy właściwym polu. Lista: nazwa pliku → obie linie albo „nothing shown”; ostrzeżenie o powtórzonych numerach zostaje.
6. Testy Vitest: schematy, store, formularz bez wpisu, podgląd (kolejność odpowiedzi, błędy pól), gotowe szablony.

## Faza 4: dokumentacja
- `architectural_patterns.md` (sekcja Discord, komendy, v6 schematu), `frontend_conventions.md`, `CLAUDE.md` (stack, opis Discorda, struktura).

## Kryteria odbioru
- `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `pnpm lint`, `pnpm type-check`, `pnpm test:unit` bez błędów.
- `0160. Oshi No Ko OP2` z wpisem AniList i szablonem „Opening / Ending” daje `Oshi No Ko` / `Opening 2`; to samo bez cyfry daje `Opening`.

**Do sprawdzenia ręcznie** (wersja dev):
- Foldery w każdym z czterech dawnych trybów pokazują po aktualizacji to samo.
- Zmiana szablonu podczas odtwarzania widać od razu na Discordzie i w karcie statusu.
- Plik z wpisem i bez wpisu w folderze z `{{ anilist or file }}`.
- Nowy scrobble ma w bazie dev tytuł i numer wpisu AniList.

## Poza zakresem
Pokazywanie w historii i uzupełnianie starszych scrobbli (#38), podpowiadanie wpisów (#44).
