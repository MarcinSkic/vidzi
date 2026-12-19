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
