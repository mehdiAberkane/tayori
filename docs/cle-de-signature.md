# Clé de signature des mises à jour

Chaque Tayori installé contient la **clé publique** (`plugins.updater.pubkey` dans
`src-tauri/tauri.conf.json`) et n'installe une mise à jour que si elle est signée par
la **clé privée** correspondante, pour la version annoncée (`requireSignedVersion`).

| Élément | Où |
|---|---|
| Clé privée | `~/.tauri/tayori.key` (hors du dépôt) et secret `TAURI_SIGNING_PRIVATE_KEY` de l'environnement `release` |
| Mot de passe | gestionnaire de mots de passe et secret `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` de l'environnement `release` |
| Clé publique | `~/.tauri/tayori.key.pub` et `src-tauri/tauri.conf.json` |

## Créer la clé (une fois)

```bash
npx tauri signer generate -w ~/.tauri/tayori.key
```

Choisir un mot de passe, puis copier le contenu de `~/.tauri/tayori.key.pub` dans
`plugins.updater.pubkey` de `src-tauri/tauri.conf.json`. Garder une copie de
`~/.tauri/tayori.key` et de son mot de passe dans un gestionnaire de mots de passe :
sans eux, plus aucune mise à jour automatique n'est possible.

## Les secrets : l'environnement `release`

Un secret **de dépôt** est lisible par tout workflow de n'importe quelle branche. Les
deux secrets vont donc dans l'**environnement** `release` (Settings → Environments →
New environment → `release`), limité aux tags `v*` (« Deployment branches and tags » →
« Selected branches and tags » → règle de tag `v*`).

```bash
gh secret set TAURI_SIGNING_PRIVATE_KEY --env release < ~/.tauri/tayori.key
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --env release
gh secret list --env release
```

## Publier une version

1. Mettre le numéro dans `package.json` et `src-tauri/Cargo.toml` (les tests vérifient
   qu'ils sont égaux), ajouter sa section `## vX.Y.Z` dans `docs/notes-de-version.md`.
2. Fusionner, puis pousser le tag : `git tag v0.2.0 && git push origin v0.2.0`.
3. Le workflow `Release` refuse un tag qui ne correspond pas à la version et attend les
   vérifications de la CI. Puis trois jobs, chacun sur sa machine :
   - `build` construit l'installeur Windows, sans secret ;
   - `sign`, seul à recevoir la clé, le signe avec la CLI Tauri et rien d'autre
     (paquets npm installés sans leurs scripts, ni compilation ni empaquetage) ;
   - `publish` vérifie la signature avec la clé publique de `tauri.conf.json`,
     écrit `latest.json` et `SHA256SUMS.txt`, puis crée la release.

## Clé perdue ou compromise

Une installation ne connaît que la clé publique avec laquelle elle a été construite.

- **Remplacement préventif** : publier une version de transition qui contient la
  nouvelle clé publique mais est encore signée avec l'ancienne ; ensuite seulement,
  remplacer les secrets.
- **Clé compromise ou perdue** : remplacer la clé publique et les secrets ; les
  installations existantes n'accepteront plus de mise à jour automatique et devront
  réinstaller une fois à la main depuis la page des releases (vérifier l'empreinte
  avec `SHA256SUMS.txt`).
