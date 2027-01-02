# Discord nie odpowiada: własna obsługa pipe'a (#52)

**Cel:** brak odpowiedzi Discorda nie blokuje już aktywności. Połączenie zamyka się samo, a następne pliki pojawiają się normalnie. Zmiana tylko w Ruście, bez nowych bibliotek.

## Przygotowanie
- Worktree `F:\repos\vidzi-discord-pipe`, gałąź `fix/discord-pipe` od `origin/main` (`ea04cb7`, już z ustawieniami w oknie z PR #54). Obecny katalog na `main` zostaje nietknięty.
- Po akceptacji plan trafia do `.claude/.plans/Discord pipe — plan.md` w worktree, a realizacja idzie przez skill `plan-execution`.

## Kroki
1. **Nowy `discord/pipe.rs`** (sam transport): otwiera pierwszy dostępny pipe z `discord-ipc-0`…`9`. `exchange(opcode, json)` wysyła nagłówek i treść jednym zapisem i czyta całą odpowiedź. Limit 5 s na wymianę, odpowiedź najwyżej 1 MiB.
2. **Błędy:** osobno „Discord zamknięty”, „brak odpowiedzi” i „zła odpowiedź”. Po każdym połączenie jest porzucane, więc spóźniona odpowiedź nie pomiesza się z następną.
3. **`discord/client.rs`:** zadanie `tokio` i kanał `tokio::mpsc` zamiast wątku. Bez zmian: liczy się najnowsza wiadomość, ping co 15 s, łączenie tylko gdy jest co pokazać.
4. **Przerywanie czekania:** „nic nie pokazuj” (koniec odtwarzania, wyłączony przełącznik) i zamykanie aplikacji od razu zrywają połączenie. Nowy plik nie przerywa trwającej wymiany, zostanie wysłany zaraz po niej.
5. **Po przekroczeniu limitu** na działającym połączeniu: od razu jedna próba od nowa, potem co 15 s. Zamknięty Discord jak dotąd: próba co 15 s.
6. **Log:** `warn` z etapem (handshake, aktywność, ping), bez treści i nazw plików. Powtarza się dopiero, gdy Discord w międzyczasie odpowiedział, więc zawieszony Discord nie zapełni logu.
7. **Treść aktywności** składamy sami przez `serde_json`, pola identyczne jak dziś (pilnuje tego istniejący test). Z `Cargo.toml` i `Cargo.lock` znika `discord-rich-presence`.
8. **`discord/state.rs`:** tylko testy, dopasowane do nowego kanału.
9. **Dokumentacja:** sekcja o wątku w `architectural_patterns.md`; lista bibliotek i struktura w `CLAUDE.md`.

## Testy
- Udawany Discord na prawdziwym pipe o losowej nazwie, z krótkimi limitami: milczy po pingu, milczy w chwili końca odtwarzania, wysyła tylko część odpowiedzi, podaje absurdalną długość, zamyka się w trakcie rozmowy.
- Dodatkowo: nowy plik w trakcie czekania, odmowa Discorda, ponowne połączenie pokazuje najnowszy plik. Na koniec `cargo fmt --check`, `clippy`, `cargo test`.
- **Ręcznie u Ciebie** (`pnpm tauri:dev`, zainstalowane Vidzi zamknięte): start, zmiana pliku, pauza, koniec, przełącznik, restart Discorda. Oraz wstrzymanie procesów Discorda w Monitorze zasobów i wznowienie: aktywność ma wrócić bez restartu Vidzi.

## Ryzyka
- `tokio` nie anuluje niedokończonego *zapisu* przy zamykaniu pipe'a. Nasze wiadomości są małe i powinny mieścić się w buforze, więc dotyczyłoby to tylko skrajnego przypadku. Zawieszony odczyt, czyli ten błąd, jest anulowany.
- Przyczyna milczenia Discorda pozostaje hipotezą. Jeden zapis może ją usunąć, a limit czasu działa niezależnie od niej.

## Do decyzji: wydanie
- „1.6.1 od `main`” nie byłoby samą poprawką: na `main` są już niewydane #18, #24 i #12. **Proponuję** wydać wszystko razem z `main` jako 1.7.0 zaraz po tej zmianie.
- Alternatywa: prawdziwe 1.6.1 z gałęzi od tagu `v1.6.0`, z przeniesioną poprawką (`client.rs` jest tam identyczny). Wymaga odejścia od procedury wydania, która zakłada `main`.
- Po wydaniu przypomnę o porządkach w bazie z #18 („Po zrobieniu”).
- Samo wydanie, commit i PR dopiero po Twojej osobnej zgodzie.
