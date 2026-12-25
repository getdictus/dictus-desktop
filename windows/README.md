# PR #157 : essai du paquet Windows x64

Essai du 25/12/2026 dans la VM `dictus-win`, snapshot `clean-no-vcredist` (Windows 11 sans runtime Visual C++). **Essai incomplet : la dictée n'a pas été faite.**

- Paquet : `Dictus_0.3.1_x64-setup.exe`, artefact `handy-pr-157-x86_64-pc-windows-msvc` du run 51821586080 (job Windows réussi).
- Commit construit : `252917abf835a6424ebef6c1f00d87d316884292`, merge de `732d45c5` dans `3ad3dfe4`.
- sha256 de l'installeur : `be32f87db19160f657df9a33682477b6e759400efddb109cc1d46b25ab67a972`

| Point | Constat |
| --- | --- |
| Installation silencieuse, compte `dictus` | OK, tâche terminée avec le résultat 0 |
| Démarrage | Process 7108, version 0.3.1, fenêtre affichée ([capture](01-demarrage.png)) |
| Durée observée | Process présent et réactif 48 s après son lancement. **Le contrôle à 60 s n'a pas été fait.** |
| Modèle Parakeet V3 | Fichiers copiés dans la VM, sha256 de l'archive vérifié. **Chargement par l'app non observé.** |
| Dictée, Bloc-notes, Historique | **Non testés** |

Arrêt : un garde-fou de la machine hôte a refusé la commande qui faisait le contrôle à 60 s puis relançait l'app. Ce refus ne vient pas de Dictus.

Journal de l'app au lancement (extrait, heure UTC) :

```
[2026-12-25][17:51:22][dictus_app_lib::managers::history][DEBUG] Database already at latest version 7
[2026-12-25][17:51:22][dictus_app_lib::managers::transcription][INFO] Whisper accelerator set to: auto, gpu_device: auto
[2026-12-25][17:51:22][dictus_app_lib::managers::transcription][INFO] ORT accelerator set to: auto
[2026-12-25][17:51:22][dictus_app_lib::overlay][DEBUG] Recording overlay window created successfully (hidden)
```
