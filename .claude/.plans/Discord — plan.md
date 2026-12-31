# Discord Rich Presence — „co oglądam” (plan na kiedyś, po merge'u)

> Życzenie użytkownika 2026-12-17, plan zaakceptowany do zapisu. Realizacja **po merge'u** na `main`
> (i po mpv, folderze/`location`, edycji scrobbli). Szczegóły do doprecyzowania przy realizacji.

## Cel
- Aplikacja pokazuje na Discordzie, co jest teraz oglądane: tytuł, obrazek, postęp.
- Zasada nadrzędna: lepiej nic nie wysłać niż wysłać coś błędnego.

## Komunikacja z Discordem
- Discord Rich Presence nie działa przez gRPC, tylko przez lokalne IPC: named pipe `\\.\pipe\discord-ipc-0..9`, ramki JSON (opcode + długość).
- Potrzebna aplikacja w Discord Developer Portal (client id); obrazki z assetów aplikacji albo z zewnętrznego URL.
- Inspiracja: github.com/greendoescode/vlc-rpc — przejrzeć: wybór ID, aktualizacja/wyczyszczenie presence, reconnect, gdy Discord startuje później.
- Do oceny: gotowy crate (np. `discord-rich-presence`) vs własny klient pipe'a (to samo co w adapterze mpv z F2.5).

## Założenie 1: defensywnie, tylko sprawdzone dane
- Presence wysyłany tylko, gdy tytuł pochodzi z potwierdzonego źródła (mapowanie użytkownika z założenia 2).
- Brak mapowania albo niepełne dane → presence wyczyszczony (nic, a nie zgadywanie z nazwy pliku).
- Pauza, stop, zamknięty odtwarzacz → wyczyszczenie albo stan „paused” (do decyzji).

## Założenie 2: system „co oglądasz”
- Plik z folderu bez mapowania → w oknie/trayu propozycja: „wklej link (np. AniList) dla tego folderu”.
- Mapowanie folder → wpis AniList (id, tytuł, okładka) zapisane w bazie (nowe `M::up`), pobrane raz z API AniList (GraphQL).
- Zależy od kolumny `location`/folderu z planu „Folder pliku” (§5) — bez pełnej ścieżki nie ma czego mapować.
- Do ustalenia: mapowanie na folder czy na wzorzec nazwy (regex jak MyAnimeJourney) i numer odcinka.

## Kolejne kroki (gdy przyjdzie czas)
- Analiza vlc-rpc + protokołu IPC Discorda (spike w scratchpadzie).
- Decyzje: crate vs własny klient, gdzie edytować mapowania, ustawienie „włącz Discord” (domyślnie wyłączone?).
- Prywatność: przełącznik w trayu „ukryj aktywność” na szybko.
- Wdrożenie po: merge, mpv, folder/`location`, edycja scrobbli w UI.

---

# Część 1: nazwa pliku z bezpiecznych folderów (#22)

> Zaakceptowana 2026-12-30. Następne części: #33 (zakładka Discorda), #34 (postęp), #35 (AniList, akcje pod prawym przyciskiem).

## Wyniki próby na żywym Discordzie
- Client id `1587787546350321666` (jawny), bez OAuth. Crate `discord-rich-presence` 1.2.0 (MIT) działa; jest blokujący i nie ma limitów czasu, stąd osobny wątek.
- `connect()` crate'a nie zgłasza odrzuconego handshake'u: odpowiedź ma wtedy opcode 2 zamiast 1. Dlatego `connect_ipc` + własne wysłanie `{"v":1,"client_id":…}` (opcode 0) i sprawdzenie odpowiedzi.
- `set_activity` nie czyta odpowiedzi: po każdym wysłaniu trzeba wywołać `recv()`. Odmowa to `"evt":"ERROR"` z `data.message`.
- `details`: 2–128 jednostek UTF-16, poza tym błąd 4000.
- Ping (opcode 3) dostaje odpowiedź z opcode 4. Zamknięcie połączenia usuwa aktywność. Licznik czasu Discord dodaje sam.

## Zachowanie
- `discordSafeFolders`: lista ścieżek, domyślnie pusta = funkcja wyłączona (bez wątku i połączenia). Czytana przy starcie.
- Wysyłana tylko nazwa pliku bez rozszerzenia, wzięta z `location`, i tylko dla `source` = `file` wewnątrz bezpiecznego folderu (rekurencyjnie). W razie wątpliwości nic.
- Tylko główny scrobble i tylko gdy gra. Jeśli nie jest bezpieczny, nic, nawet gdy inne okno gra bezpieczny.
- Discord nie działa → ponowienie co 15 s, bez wpływu na scrobblowanie i zamykanie aplikacji.

## Kroki (jedna faza, tylko Rust)
1. `Cargo.toml`: `discord-rich-presence = "1.2"` z komentarzem, po co.
2. `settings.rs`: `discord_safe_folders: Vec<String>`. Każdy wpis musi być pełną ścieżką (`X:\…` albo `\\serwer\udział…`, `/` dozwolone), bez członów `.` i `..`; inaczej `InvalidSettings` z nazwą klucza. Testy.
3. `cut_to_utf16` i `utf16_len` z `tray.rs` przenieść do małego `text.rs` (razem z ich testami), bo używa ich też Discord.
4. `discord/presence.rs`, czyste: `presence_text(scrobble: Option<&ScrobbleModel>, is_playing: bool, safe_folders: &[String]) -> Option<String>`. Porównanie całymi członami, bez wielkości liter (też polskich), końcowy `\` bez znaczenia, `.`/`..` w ścieżce pliku → `None`. Tekst poniżej 2 jednostek → `None`, powyżej 128 → ucięty z `…`. Testy: podfolder, `Anime` vs `Anime2`, inny dysk, UNC, cały dysk, wielkość liter, `..`, strumień, płyta, brak ścieżki, pauza, długość, brak folderów, tytuł nigdy nie wychodzi.
5. `scrobbler/tracker.rs`: `shown_is_playing()` z tej samej kolejności co `shown()`. Test, także dla `TimedOut` (nadal gra) i pauzy.
6. `discord/client.rs`: `DiscordPresence` (`start(safe_folders)`, `update(scrobble, is_playing)`), wątek `std::thread` i kanał `std::sync::mpsc`. Kanał dostaje tylko zmiany. Pętla: `recv_timeout(15 s)`, z zaległych wiadomości liczy się ostatnia. Jest tekst → w razie potrzeby połącz, wyślij, przeczytaj odpowiedź; bez zmian → ping. Brak tekstu → zamknij połączenie. Błąd → porzuć połączenie, ponów po 15 s. Aktywność: typ Watching, `status_display_type` Details, `details` = tekst.
7. Podpięcie w `scrobbler/service.rs` obok `status.apply`; tworzenie w `start` z ustawień. Zamykanie aplikacji nie czeka na wątek; koniec procesu zamyka pipe.
8. Logi: brak Discorda → `debug`; odrzucony client id albo `ERROR` → `warn`, raz na tę samą przyczynę. Nigdy nazwy pliku, ścieżki ani treści, którą mogłaby je zawierać.
9. Dokumentacja: `CLAUDE.md` (struktura, stack, klucz w `settings.json`), `architectural_patterns.md` (sekcja o Discordzie).

## Do sprawdzenia ręcznie
Plik z bezpiecznego folderu i podfolderu; plik spoza niego; pauza i wznowienie; zamknięcie odtwarzacza; „Quit”; Discord uruchomiony po Vidzi i zrestartowany w trakcie.

---

# Część 2: zakładka Discorda w oknie (#33)

Kolejny commit na `feat/discord-presence`, bez nowych crate'ów i paczek npm.

## Zachowanie
- **Układ okna:** pod kartą statusu dwie główne zakładki, „Statistics” (wszystko, co jest dziś) i „Discord”. Nie obok History / Files, bo tam nad tabelą są filtry i wykres, które Discorda nie dotyczą.
- **Zakładka Discord:** włącznik, lista folderów, „Add folders” (systemowe okno wyboru, można zaznaczyć kilka), usuwanie i przełącznik „File name / Title” przy każdym folderze.
- **Zmiany działają od razu,** najpóźniej po około sekundzie, bez restartu.
- **Folder w folderze:** decyduje ustawienie najgłębszego pasującego.
- Nowy folder zaczyna od „File name”. Bez folderów nadal nic nie wychodzi.

## Decyzje (2026-12-30)
1. **Jeden włącznik zamiast dwóch:** „Show on Discord” w trayu i w zakładce to ten sam, zapamiętany stan. Osobne „ukryj” obok „wyłącz” robiłoby to samo, a gdyby wracało po restarcie, mogłoby coś niechcący pokazać.
2. **Brak tytułu w metadanych → nic nie wysyłamy.** Nazwa pliku nie jest zastępstwem. VLC podaje tytuł czasem sekundę lub dwie później, więc aktywność pojawi się dopiero wtedy. Tytuły z zaufanego źródła przyjdą z #35.
3. **`discordSafeFolders` znika z `settings.json`,** bo żadne wydanie go nie miało.

## Faza 1: Rust
1. `db/mod.rs`: migracja v3. Tabela `discord_folders` (`path`, `shown_text`: `file_name` / `title`) i jednowierszowa `discord_settings` (`enabled`, domyślnie 1).
2. Nowy `db/discord.rs`: odczyt, dodawanie, zmiana, usuwanie. Walidacja z `settings.rs` przechodzi tutaj; ten sam folder inną wielkością liter lub z końcowym `\` to duplikat.
3. Nowy `discord/state.rs`: `DiscordState` jako stan Tauri, wzór ze `StatusState`. Zmiana idzie do bazy, potem do pamięci, potem zdarzenie `discord-changed` i odświeżenie traya. **Wyjątek: wyłączenie działa od razu, nawet gdy zapis do bazy się nie uda;** błąd jest wtedy zgłaszany.
4. `presence.rs`: wybór najgłębszego folderu oraz nazwy albo tytułu; w trybie tytułu pusty lub brakujący tytuł daje `None`. Tytuł ma te same limity długości i nadal wymaga pliku z bezpiecznego folderu.
5. `client.rs`, `service.rs`: lista czytana ze stanu przy każdym zdarzeniu. Wątek startuje zawsze, połączenie dopiero, gdy jest co pokazać.
6. `commands.rs`: `get_discord_config`, `add_discord_folders`, `set_discord_folder_text`, `remove_discord_folder`, `set_discord_enabled`.
7. `tray.rs`: pozycja z ptaszkiem „Show on Discord”.
8. Testy: migracja z v2 z zachowaniem scrobbli, duplikaty, folder w folderze, tytuł i jego brak, wyłączenie przy zablokowanej bazie.

## Faza 2: Vue
1. `types/discord.ts` (Zod), funkcje w `services/tauri.ts`, store `discord.ts` na wzór `update.ts`.
2. `DiscordTab.vue` i wiersz folderu, `switch` z shadcn-vue. Przy „Title” krótka informacja, że pliki bez tytułu się nie pokażą. Stany: ładowanie, błąd, pusta lista z krótkim wyjaśnieniem. Błędy akcji jako toast.
3. `MainPage.vue`: główne zakładki. Ukryte statystyki zostają zamontowane, żeby filtry się nie zerowały.
4. Testy schematu i store'a.

## Na koniec
- Dokumentacja (`CLAUDE.md`, wzorce, konwencje frontendu), obaj recenzenci, pełne testy, zgoda na commit.
- **Do sprawdzenia ręcznie:** dodanie folderu podczas grania, zmianę nazwa / tytuł, usunięcie, wyłącznik w trayu i w oknie (mają się zgadzać), stan po restarcie, filtry po powrocie na Statistics, oba motywy.
- **Poza zakresem:** pasek czasu (#34), AniList i prawy przycisk (#35), stan połączenia z Discordem w oknie.

---

# Część 3: postęp na Discordzie (#34)

> Zaakceptowana 2026-12-30. Tylko Rust, bez nowych zależności, migracji i zmian w oknie.

## Zachowanie
- Pasek czasu zgodny z pozycją w pliku. Discord dostaje godzinę początku i końca (`timestamps.start` / `end`, ms) i sam przesuwa pasek.
- Aktualizacja: zmiana tekstu od razu; te same teksty, ale początek różny o ponad 3 s → poprawka, najwyżej raz na 5 s. Poza tym nic nie jest wysyłane.
- Pauza nadal usuwa aktywność; po wznowieniu czasy liczone są od nowa.
- Transmisja na żywo albo długość nieznana → bez paska, licznik Discorda jak dotąd. Tylko długość podana przez odtwarzacz, nigdy nasz szacunek.
- Prędkość inna niż 1× świadomie pominięta: pasek jest co jakiś czas poprawiany.

## Kroki
1. Próba na żywym Discordzie: pasek i jego aktualizacje.
2. `scrobbler/engine.rs`: `StatusUpdate` dostaje pozycję w sekundach i podaną długość, `None`, gdy nieznane albo na żywo. Liczenie scrobbli bez zmian. Te pola nie trafiają do okna.
3. `discord/progress.rs`, czyste, zegar jako argument: czasy początku i końca oraz decyzja, czy wysłać poprawkę.
4. `discord/state.rs`, `client.rs`: razem z tekstem idą czasy. Odpowiedź bez pozycji (`TimedOut`, `Loading`) nie zmienia czasów.
5. Testy: zwykłe granie bez poprawek, przewinięcie w obie strony, wznowienie po pauzie, zapętlenie, nowy plik, transmisja, brak długości, limit 5 s, ponowne połączenie.
6. Dokumentacja (`architectural_patterns.md`), `rust-code-reviewer`, testy.

## Do sprawdzenia ręcznie
Pasek w mpv i VLC, przewinięcie, pauza i wznowienie, zapętlenie, następny plik, radio lub transmisja, restart Discorda w trakcie.

---

# Część 4: AniList dla folderów (#35)

> Zaakceptowana 2026-12-30.

Reszta czeka w issues: #18, #37, #38, #39, #40.
Gałąź `feat/discord-anilist`. Bez nowych crate'ów i paczek npm.

## Zachowanie
- Przy folderze jest trzeci wybór: „File name / Title / **AniList**”. Pod wierszem rozwija się formularz: link → „Fetch” → okładka, tytuł do poprawienia i regex odcinka → „Save”. Do zapisu nic się na Discordzie nie zmienia.
- Na Discordzie: tytuł, pod nim „Episode 2”, okładka i pasek czasu. Bez numeru w nazwie → bez drugiej linii. Bez okładki → bez obrazka.
- Przełączenie na „File name” i z powrotem nie gubi wpisu AniList.
- AniList dostaje tylko numer wpisu, i tylko po kliknięciu „Fetch”. Nigdy nazwy pliku ani ścieżki.

## Faza 0: próba na Twoim Discordzie (przed kodem)
1. Mały skrypt Node w katalogu tymczasowym pokazuje przez chwilę „BanG Dream! 2nd Season”, „Episode 2” i okładkę (wpis 101633). Znajomi mogą to zobaczyć.
2. Sprawdzamy: czy Discord przyjmuje adres okładki z AniList, jak przycina pionowy obrazek i który rozmiar wygląda dobrze. Jeśli okładka nie przejdzie, wracam do Ciebie przed dalszą pracą.

## Faza 1: Rust
3. `db/mod.rs`, migracja v4: tabela `anilist_entries` (`id` z AniList, `title`, `cover_url`, `fetched_at`). `discord_folders` trzeba przepisać do nowej tabeli, bo stary `CHECK` nie zna wartości `anilist`; dochodzą `anilist_id` i `episode_regex` (NULL = domyślny, pusty = bez numeru). Dotychczasowe foldery zostają.
4. Nowy `anilist.rs`: numer z linku `anilist.co/anime/…` (link do mangi → błąd) i jedno zapytanie z limitem 10 s. Tytuł angielski, a gdy go brak, romaji. Osobne komunikaty: zły link, brak wpisu, za dużo zapytań, brak połączenia. `reqwest` dostaje jawnie `native-tls`, który i tak jest już wkompilowany przez updater.
5. Nowy `discord/episode.rs`, czysty: domyślny regex `(?i)\bS\d+E(\d+)|\s-\s(\d+)(?:v\d+)?(?:\s|$)`. Liczy się pierwsza grupa, która coś złapała, `02` → `2`. Coś, co nie jest liczbą do 4 cyfr → bez numeru.
6. `presence.rs`: zamiast samego tekstu zwraca tytuł, odcinek i okładkę. Zasady bezpieczeństwa bez zmian: tylko plik z folderu na liście, decyduje najgłębszy. Numer z nazwy wyciętej ze sprawdzonej ścieżki.
7. `progress.rs` i `client.rs`: nowe pola w porównaniu „czy coś się zmieniło” i w aktywności (`state`, `large_image`). W logach nadal żadnych tytułów.
8. `db/discord.rs`, `state.rs`, `commands.rs`: `fetch_anilist_entry(link)` tylko pobiera, `set_discord_folder_anilist(path, entry, episodeRegex)` zapisuje wszystko w jednej transakcji i działa od razu. Zły regex → błąd i brak zapisu. Zapytanie do sieci nie blokuje bazy.
9. `preview_episodes(path, regex)`: tylko odczyt nazw plików leżących bezpośrednio w folderze, w formularzu np. „13 of 13 files, episodes 1–13” i lista niepasujących.
10. Testy: migracja z v3 z zachowaniem folderów, linki, odpowiedzi AniList (z tekstu, bez sieci), regex na wzorach nazw, najgłębszy folder, OVA dziedziczące po sezonie, brak okładki, zmiana samego odcinka, zły regex.

## Faza 2: Vue
11. `types/discord.ts`, `services/tauri.ts`, `stores/discord.ts`: nowe pola i trzy komendy, każda odpowiedź przez Zod.
12. `DiscordFolderRow.vue`: trzeci wybór, a przy AniList miniatura, tytuł i „Edit”. Nowy `DiscordAnilistForm.vue`: rozwijany pod wierszem, więc bez nowego komponentu okna. Stany: pobieranie, błąd, podgląd odcinków. Testy schematów i store'a.

## Na koniec
13. Dokumentacja (`CLAUDE.md`, wzorce, konwencje frontendu), obaj recenzenci, pełne testy, Twoja zgoda na commit. Wydanie osobno, przez `github-release`.
14. **Sprawdzasz ręcznie:** BanG Dream! 2nd Season w mpv i VLC, następny odcinek, `01. BanG Dream!` razem z `OVA`, Steins;Gate (`S01E01`), zły link, brak sieci, własny regex, przełączanie trybów, restart Vidzi.

## Ustalone wcześniej
- Foldery OP/ED zostają na „File name”, a numery typu `0002. ` będą widoczne do czasu #37.
- AniList obejmuje też podfoldery: `OVA` pokaże tytuł sezonu, dopóki nie dostanie własnej konfiguracji.
- Folder z odcinkami różnych serii poza zakresem (#39).

## Decyzje
- **Podgląd odcinków (9):** nie był w minimum, ale bez niego regex poprawia się w ciemno. Zostaje.
- **Poprawiony tytuł** należy do wpisu AniList, więc zmienia się we wszystkich folderach z tym wpisem.
- **Okładka:** zapisujemy jej adres, nie plik. Gdy AniList ją podmieni, wystarczy ponowne „Fetch”.
- **Regulamin AniList:** użycie niekomercyjne jest darmowe, masowe pobieranie zabronione (u nas jedno zapytanie na kliknięcie). Zakazane są też „konkurencyjne” usługi śledzenia anime. Moim zdaniem lokalny scrobbler do nich nie należy, ale to moja interpretacja.


# Część 5: dane AniList dla pojedynczych plików (#39)

> Zaakceptowana 2026-12-30.

Gałąź `feat/discord-files`. Bez nowych crate'ów i paczek npm: menu i modal są w `reka-ui`, dochodzą tylko pliki shadcn-vue.

## Zachowanie
- Prawy przycisk na scrobblu w History → „Add AniList entry…” (albo „Edit…”) i „Remove AniList entry”. Modal: link → „Fetch” → okładka i tytuł → „Save”. Zmiana działa od razu, także dla pliku, który właśnie gra.
- Discord pokazuje tytuł, okładkę i pasek czasu, bez drugiej linii. „OP2” z nazwy pliku to zadanie #37.
- **Pierwszeństwo:** wpis pliku wygrywa z każdym ustawieniem folderu. Plik nadal musi leżeć w folderze z listy, inaczej nic nie pokazujemy.
- Czwarty tryb folderu, „Per file”: plik bez własnego wpisu nic nie pokazuje.
- Pozycje menu są nieaktywne, z krótkim powodem, gdy scrobble nie ma ścieżki, nie jest plikiem albo leży poza folderami z listy.

## Faza 1: Rust
1. `db/mod.rs`, migracja v5: tabela `discord_files` (`path`, `anilist_id`) oraz `discord_folders` przepisana z wartością `per_file` w `CHECK`. Foldery i wpisy zostają.
2. `db/discord.rs`: `DiscordConfig.files`, zapis i usuwanie wpisu pliku, `ShownText::PerFile`. Zapis wpisu AniList wspólny z folderami. Usunięcie folderu nie kasuje wpisów jego plików.
3. `presence.rs`: najpierw folder z listy, potem wpis pliku, na końcu tryb folderu. Ścieżki porównywane jak dotąd: bez wielkości liter, `/` = `\`.
4. `state.rs`, `commands.rs`, `lib.rs`: `set_discord_file_anilist(path, entry)` i `remove_discord_file(path)`, w transakcji. Rust sam sprawdza, czy plik leży w folderze z listy.
5. Testy: migracja z v4, pierwszeństwo, „Per file” bez wpisu, plik poza folderami, wielkość liter, wspólny wpis pliku i folderu.

## Faza 2: Vue
6. `components/ui/context-menu` i `dialog` z shadcn-vue. `DataTable.vue` dostaje opcjonalny slot z menu wiersza, na tyle ogólny, żeby #18 dodało edycję i usuwanie, także w Files.
7. Z `DiscordAnilistForm.vue` i `useAnilistForm.ts` wydzielam wspólną część (link, okładka, tytuł). Folder dokłada regex, modal pliku nie. Ostrzeżenie o wspólnym tytule obejmuje też pliki.
8. Nowe `ScrobbleMenu.vue` i `FileAnilistDialog.vue`. Modal trzyma kopię scrobbla, bo tabela odświeża się na żywo. Po zamknięciu fokus nie może zginąć.
9. Typy Zod, `services/tauri.ts`, store, tryb „Per file” w `DiscordFolderRow.vue` z liczbą plików z wpisem. Testy schematów, formularza i warunków menu.

## Na koniec
10. Dokumentacja, obaj recenzenci, pełne testy, raport z „Nowe w Rust”, commit po Twojej zgodzie.
11. **Sprawdzasz ręcznie:** opening w mpv i VLC, zmiana i usunięcie wpisu w trakcie grania, plik w folderze AniList, stary scrobble bez ścieżki, restart Vidzi.

## Poza tą gałęzią
- **#44:** drzewo folderów i plików z wyszukiwarką, oznaczanie nieistniejących ścieżek, podpowiadanie wpisów AniList. Do tego czasu lista folderów zostaje płaska.
- **#37:** druga linia, np. „OP2” albo „Opening 2”.

## Decyzje (2026-12-30)
- Menu tylko w History. W Files dojdzie w #18, bo wiersz łączy tam pliki o tej samej nazwie i nie ma ścieżki.
- Podpowiadanie i drzewo są w #44, więc ta gałąź zamyka #39.
- Wpis jest przypisany do ścieżki: po przeniesieniu pliku trzeba go ustawić ponownie.

## Dodatek (2026-12-31): karta statusu pokazuje to, co Discord
- `Status.discord` (`title`, `detail`, `coverUrl` albo `null`) liczone tą samą funkcją co aktywność na Discordzie, przy każdej odpowiedzi odtwarzacza. Bez nowego zdarzenia, więc zawsze dotyczy pliku z tego samego statusu. Zmiana ustawień widoczna po najbliższej odpowiedzi.
- Karta: tytuł i druga linia (jeśli jest) zamiast tytułu lub nazwy pliku. Po lewej kwadratowa okładka w ramce, przycięta jak na Discordzie; dopasowuje się do wysokości tekstu i jej nie powiększa. Bez okładki układ jak dotąd.
- Tooltip na tytule: pełna ścieżka (adres dla streamu), a gdy jej brak, nazwa.
- Gdy Discord nic by nie pokazał (plik spoza listy, wyłączony przełącznik), karta wygląda jak dotąd. Pauza niczego w karcie nie zmienia, chociaż Discord wtedy nic nie pokazuje.
- „Also open” i tooltip w zasobniku bez zmian.
- **Przycisk w linii tytułu, maksymalnie po prawej:** „Add AniList entry” albo „Edit AniList entry”, gdy plik ma własny wpis. Otwiera ten sam modal co menu w History, także podczas pauzy. Gdy wpisu nie da się ustawić, jest nieaktywny, z tym samym powodem co w menu (w tooltipie). Nie powiększa karty; w wąskim oknie skraca się tytuł, a nie przycisk.
