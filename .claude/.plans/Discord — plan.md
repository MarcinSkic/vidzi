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
