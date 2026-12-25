# Build de test groupé du 25/12/2026 : #112, #140, #143, #147, #150

Branche `test/mac-windows-2026-12-25`, tête `8ae7273547c2bdbfeafc8fbf9447a9dba0db90fe`, base `f2e7994a3a7a65c2bcf414e97fb6939006c38b8a`.
Build : https://github.com/getdictus/dictus-desktop/actions/runs/51775114755

## Suite, avant le build

- Rust : 352 passés, 0 échec, 0 ignoré (`cargo-test.txt`). `cargo fmt --check` propre.
- Clippy : 22 avertissements, 23 sur la base, aucun nouveau.
- Playwright 34/34, ESLint, Prettier, `tsc` et `vite build` sans erreur, 19 langues complètes.

## Signature

- Mac Apple Silicon et Intel : Developer ID, `.app` et DMG notarisés (« Accepted ») et agrafés, `spctl` : « Notarized Developer ID ».
- Windows x64 : pas de signature Authenticode (table vide dans l'installateur, sha256 `f2a973ba5a3e6108178f9f17906ddf2c057bdfe25f5db6f1633bc2a23d9c7e28`).

## VM Windows (`dictus-win`, snapshot `clean-no-vcredist`), build de Pierre

Le snapshot contient déjà un ancien profil Dictus (réglages, Historique vide).

| Contrôle                                                                     | Résultat                                                                | Capture    |
| ---------------------------------------------------------------------------- | ----------------------------------------------------------------------- | ---------- |
| Installation NSIS, sans VC++                                                 | OK, 24 s                                                                |            |
| Démarrage                                                                    | OK, 0.3.1                                                               | `01`       |
| Dictée réelle : Ctrl+Espace tenu, voix du corpus dans le micro virtuel SPICE | OK, WER 0, texte du Bloc-notes identique à l'Historique (71 caractères) | `02`       |
| Son coupé pendant, rétabli après                                             | OK                                                                      | `02`       |
| « Quitter » pendant un enregistrement, son coupé                             | OK, plus de process, son rétabli                                        | `03a`      |
| Réglages retirés, puis remis à la main, app quittée                          | OK, 54 réglages sur 54                                                  | `04`, `05` |

## Mise à jour 0.3.0 vers 0.3.1 publique (build jetable, jamais pour Pierre)

Branche `test/update-low-version-2026-12-25`, `fd27a0977ead643a5547ec36554c2f835b7bea93`, https://github.com/getdictus/dictus-desktop/actions/runs/51775118314

- Échec provoqué de `install()` (TEMP et TMP non inscriptibles), pendant un enregistrement : app vivante, son rétabli puis recoupé car l'enregistrement continue, dictée suivante collée, enregistrée, son coupé puis rétabli. **Aucun message d'erreur affiché** : le bouton revient à « Update available » (`06`, `07`, `08`).
- Mise à jour réussie, pendant un enregistrement, sur la même installation : son rétabli avant l'installateur, app relancée en 0.3.1 en 11 s, aucun process bloqué, 54 réglages sur 54 et l'Historique gardés (`09`, `10`, `update-watch.txt`). La dictée en cours est perdue.
- Constat : 0.3.1 lancée avec le pack Bois remet tous les réglages par défaut ; l'Historique reste (`11`).

Les zones grises des captures masquent le Bloc-notes : le texte du corpus de voix est privé.

## Tâche planifiée remplacée (`scheduled-task-check.txt`)

Après `Register-ScheduledTask -Force`, avant le démarrage, on lit encore « Ready 0 » de l'ancienne tâche (3 essais sur 3). À la première lecture après `Start-ScheduledTask` (0,7 à 0,8 s plus tard), « Running 0x00041301 » (3 sur 3) ; l'intervalle plus court n'a pas été mesuré.
