# Automatyczne aktualizacje — analiza

Analiza do [issue #20](https://github.com/MarcinSkic/vidzi/issues/20), stan na 2026-12-19 (Vidzi 1.0.0, Tauri 2.13.1, `tauri-plugin-updater` 2.14.1). **Temat odłożony (nice to have).** Nic nie zostało zaimplementowane ani uruchomione: wnioski pochodzą z lektury kodu Vidzi, źródeł updatera i Tauri CLI (gałęzie główne, nie przypięte wersje) oraz skryptu NSIS wygenerowanego przy buildzie 1.0.0. Propozycje poniżej nie są jeszcze decyzjami.

> **Zrealizowane 2026-12-30.** Decyzje użytkownika: sprawdzanie przy starcie, co dobę i z traya; instalacja dopiero po kliknięciu w trayu albo w oknie; klucz lokalnie, z hasłem; build wydania uruchamia użytkownik. Poza analizą doszły `requireSignedVersion`, zapis położenia okna przed instalacją i `scripts/latest-json.mjs`. Stan obecny opisują `architectural_patterns.md` (Updates) i `build.md`; reszta tego pliku to analiza sprzed wdrożenia.

## Wniosek

Średnio małe zadanie. Kodu jest niewiele (jeden moduł w Ruście i pozycja w trayu), więcej uwagi wymagają klucz podpisujący, proces wydawania i test prawdziwej aktualizacji.

## Co już pasuje

- **Wersje:** updater wymaga Tauri `^2.12`.
- **Hosting:** repo jest publiczne, a adres `releases/latest/download/<plik>` działa. Wystarczy dołączać `latest.json` do wydania.
- **Autostart i skróty:** przy `/P /UPDATE` instalator pomija ostatnią stronę (więc i nasz hook) i nie uruchamia starego deinstalatora. Deinstalator z `/UPDATE` i tak nie usuwa wpisu `Run`. Skrót na pulpicie nie jest tworzony na nowo.
- **Flagi:** updater zawsze dodaje `/UPDATE`, a w trybie `passive` także `/P` i `/R` (ponowne uruchomienie aplikacji).

## Na co uważać

1. **Zapis scrobble'a nie zadziała sam.** Na Windows `install()` uruchamia instalator i kończy proces przez `std::process::exit(0)`, z pominięciem `on_exit_requested`. Hook `on_before_exit` jest synchroniczny, więc nie nadaje się do czekania na scrobblera. Kolejność: `download()` → `ScrobblerHandle::stop()` i czekanie na `done` z limitem czasu → `install(bytes)`. Zatrzymanego scrobblera nie da się wznowić, więc po błędzie `install` trzeba zrestartować aplikację.
2. **Restart w trakcie oglądania gubi postęp.** `Engine::shutdown()` zapisuje czas tylko scrobble'a, który już jest w bazie. Przed progiem licznik po restarcie rusza od zera i film może się nie zaliczyć.
3. **Build z kluczem publicznym i artefaktami updatera wymaga klucza prywatnego.** Bez `TAURI_SIGNING_PRIVATE_KEY` kończy się błędem.
4. **Dochodzi TLS**, którego projekt dotąd celowo unikał (zob. niżej).

## Klucze

Para kluczy z `pnpm tauri signer generate -w <ścieżka>`:

| | Klucz prywatny | Klucz publiczny |
|---|---|---|
| Do czego | podpisuje instalator przy buildzie (plik `.sig`) | aplikacja sprawdza nim podpis przed instalacją |
| Gdzie | poza repo, zaszyfrowany hasłem | w `tauri.conf.json`, jawnie |

- **Wyciek:** sam klucz nie wystarczy, atakujący musi jeszcze podsunąć plik, np. przejmując konto GitHub. Stąd 2FA na koncie.
- **Utrata klucza lub hasła:** zainstalowane wersje odrzucą kolejne aktualizacje; trzeba ręcznie zainstalować wersję z nowym kluczem.
- **Planowana wymiana:** wersja przejściowa podpisana starym kluczem zawiera nowy klucz publiczny, następne są podpisane nowym. Kto ją pominie, instaluje ręcznie.
- **To nie jest Authenticode** (certyfikat wydawcy dla Windows): ostrzeżenia SmartScreen zostają.

### Jak robią to inni

1. **Mały projekt, build lokalny:** klucz na dysku poza repo, kopia klucza i hasła w menedżerze haseł.
2. **Typowy open source:** klucz w GitHub Actions Secrets, wydanie buduje CI, często po ręcznym zatwierdzeniu i tylko z chronionych tagów. Trzeba ufać workflow i użytym akcjom.
3. **Firmy:** klucz w HSM lub usłudze typu Azure Key Vault / AWS KMS. Nie da się go wyeksportować: CI wysyła skrót pliku i dostaje podpis, operacje są logowane.
4. **Największe systemy:** osobne role i klucze, główny klucz offline, podpisy kilku osób (np. standard TUF).

### Propozycja dla Vidzi: poziom 1

- Klucz np. w `%USERPROFILE%\.tauri\vidzi.key`, z mocnym hasłem; kopia obu w menedżerze haseł.
- `TAURI_SIGNING_PRIVATE_KEY` wskazuje ścieżkę, więc treść klucza nie trafia do zmiennych środowiskowych.
- Build wydania uruchamia użytkownik i sam wpisuje hasło; Claude go nie widzi.
- `createUpdaterArtifacts` w osobnej konfiguracji wydania, żeby zwykły `pnpm tauri build` nie wymagał klucza. Do sprawdzenia w praktyce.

## TLS

TLS chroni połączenie z GitHubem, a podpis dowodzi pochodzenia pliku, także gdy ktoś podmieni go na serwerze. Dziś Vidzi łączy się tylko z VLC na localhost po HTTP, więc TLS nie jest wkompilowany.

| | `rustls` (domyślny) | `native-tls` |
|---|---|---|
| Implementacja | biblioteka wkompilowana w exe | Schannel wbudowany w Windows |
| Poprawki bezpieczeństwa | z nową wersją Vidzi | z Windows Update |
| Koszt | większy exe, kryptografia z kodem C/asm | mały narzut |

**Propozycja: `native-tls`**, bo Vidzi działa tylko na Windows:

```toml
tauri-plugin-updater = { version = "~2.14", default-features = false, features = ["native-tls"] }
```

**Pułapka:** Vidzi i updater używają `reqwest` 0.13, a Cargo łączy funkcje wspólnej biblioteki. Domyślne `system-proxy` updatera włączyłoby obsługę proxy także w kliencie VLC, gdzie celowo jej nie ma. Dlatego domyślne funkcje są wyłączone, a klient VLC dostaje dla pewności `.no_proxy()`. Skutek uboczny: updater nie użyje systemowego proxy.

## Zakres prac

- **Rust:** moduł `updater.rs`, pozycja w trayu, wyłączenie updatera w wersji dev. Bez paczki npm i nowych uprawnień okna.
- **Konfiguracja:** klucz publiczny, adres `https://github.com/MarcinSkic/vidzi/releases/latest/download/latest.json`, tryb `passive`, `createUpdaterArtifacts`.
- **Wydawanie:** skill `github-release` i `build.md`. `latest.json` zawiera `version` oraz `platforms.windows-x86_64` z `url` instalatora i `signature`, czyli treścią pliku `.sig` (nie ścieżką).
- **Test:** aktualizacja między dwiema wersjami, najlepiej z osobnym identyfikatorem i nazwą, żeby nie ruszyć prawdziwej bazy. Sprawdzić autostart, skróty, ponowne uruchomienie i zapis scrobble'a.
- **Użytkownik:** wygenerowanie klucza, kopia zapasowa, ręczna instalacja pierwszej wersji z updaterem.

## Do decyzji

- **Kiedy sprawdzać?** Propozycja: przy starcie i raz na dobę, plus „Check for updates” w trayu. Sam start nie wystarczy, bo aplikacja działa długo bez restartu.
- **Czy pytać przed instalacją?** Propozycja: tak, przez „Install update X.Y.Z” w trayu. Użytkownik sam wybiera moment, co w dużej mierze rozwiązuje gubienie postępu. W pełni automatyczna instalacja powinna czekać, aż VLC nic nie odtwarza.
