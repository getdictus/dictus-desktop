# PR #157, essai du paquet Mac (Apple Silicon)

25/12/2026, M1 Pro, macOS 27. Paquet de la CI, sans recompilation.

| | |
| --- | --- |
| Run | 51799564265, artefact `handy-pr-157-aarch64-apple-darwin` |
| Commit extrait par la CI | `252917abf835a6424ebef6c1f00d87d316884292` (tête `732d45c` fusionnée dans `3ad3dfe`) |
| DMG | `Dictus_0.3.1_aarch64.dmg`, sha256 `7670cc4673d0dfbf4bb85f895ddd17ebd3b93fc33f7e7df00f3a75ef280b47ea` |
| Binaire | sha256 `844468ab0fcc2a53a8566785ac849b2d11ef03d8135063b7fe3d1e329e29a204`, `arm64` |
| App | 0.3.1, `com.dictus.desktop`, `codesign --verify --deep --strict` : valide |

## Résultat

| Contrôle | Résultat |
| --- | --- |
| Binaire du paquet lancé depuis le shell | OK, interface affichée (`01`) |
| Lancement par `open`, HOME isolé | Process vivant après 2 min, sans plantage, mais **page vide** (`03`) |
| Témoin : 0.3.1 publique, même lancement par `open` | **Même page vide** (`04`), donc pas propre à la PR |
| Dictée (binaire lancé depuis le shell) | OK, une dictée |
| Texte dans l'Historique | oui, lu dans la base isolée |
| Collage dans une app | non : `Enigo state not initialized` (pas d'accessibilité) |
| Vrai raccourci clavier | non testé (`--toggle-transcription`) |

Phrase dite (`say`, haut-parleurs vers micro interne) :
> This is a test of the Dictus package. The weather is nice today and we are going to the market.

Texte obtenu (Moonshine Base) :
> This is a test of the dictus package, the weather is nice today and we are going to the market.

Mêmes mots ; une majuscule et une ponctuation diffèrent.

## Limites

- Page vide avec `open` : cause non trouvée. Tous les lancements avaient `HOME` et `CFFIXED_USER_HOME` isolés. Le second est nécessaire : avec `HOME` seul, `NSHomeDirectory()` reste le vrai dossier, et WebKit y écrirait. Un lancement par `open` sans cet isolement n'a pas été essayé.
- Écran Historique non capturé : sans accessibilité, l'app reste sur l'écran des autorisations (`02`, pris après la dictée).
- Le début de l'enregistrement a pris 8,1 s (premier usage, machine partagée chargée) : ce n'est pas une mesure de performance.

Journal utile : `journal.txt`.
