# Notes de version

Chaque section `## vX.Y.Z` est reprise telle quelle par la publication et
affichée dans Tayori, comme du texte, avant d'installer la mise à jour.

## v0.7.0

À savoir avant d'installer
- La base est convertie au premier lancement : les versions précédentes ne
  pourront plus l'ouvrir. Faites une sauvegarde avant (Réglages,
  « Sauvegarder… »).
- Pour synchroniser, installez cette version sur tous vos ordinateurs.

Synchronisation entre ordinateurs
- Plusieurs ordinateurs peuvent partager leurs données par un dossier commun,
  par exemple dans Google Drive. Elle est arrêtée au départ : Réglages,
  « Synchronisation entre ordinateurs », puis le même dossier sur chacun. Une
  copie de la base est faite avant la première fusion.
- Sont partagés : sources et catégories, articles lus et gardés, surlignages et
  notes, règles, mots-clés, rappels, produits et projets, suivi des avis de
  sécurité, intervalle d'actualisation, conservation des articles lus et
  chargement des images.
- Une source supprimée sur un ordinateur l'est sur tous, avec ses articles, même
  gardés.
- Le thème, l'image de fond, les recherches enregistrées et la clé Claude restent
  propres à chaque ordinateur. Un rappel s'affiche sur chaque ordinateur allumé.
- Les fichiers du dossier ne sont pas chiffrés : le service qui l'héberge peut
  lire vos sources, vos lectures et vos notes.

Lecture
- Vidéos YouTube : la description, la miniature et un bouton « Regarder sur
  YouTube » s'affichent dans l'article.

Fenêtre
- Tayori rouvre sa fenêtre à l'endroit et à la taille où vous l'aviez laissée.

## v0.6.1

Lecture
- Article sans contenu : une page suivie explique maintenant qu'elle ne donne
  que les titres et les liens. « Charger l'article entier » est proposé juste en
  dessous. « Toujours charger les articles entiers de cette source » le fait
  ensuite dès l'ouverture : le site voit alors votre adresse IP et l'heure de
  lecture de chaque article ouvert.

Sous le capot
- Mise à jour des composants de l'application, dont la base de données et le
  réseau. Le format de la base ne change pas.

## v0.6.0

À savoir avant d'installer
- La base est convertie au premier lancement : les versions précédentes ne
  pourront plus l'ouvrir. Faites une sauvegarde avant (Réglages,
  « Sauvegarder… »).

Lecture
- Fil en cartes : le bouton « Cartes » montre chaque article en grande carte,
  avec son image et son titre en gros ; « Liste » revient à la liste. Le choix
  est retenu. En cartes, les images sont chargées depuis les sites, qui voient
  donc votre adresse IP. Seuls les articles reçus après la mise à jour ont une
  image.

Agenda
- « Chercher une série » filtre la semaine par titre, sans tenir compte des
  accents. « Chercher sur AniList » trouve aussi les séries qui ne sortent rien
  cette semaine, pour activer leur rappel.

Corrections
- Le thème Verre ne rend plus la fenêtre noire sous Windows 11.
- La page Réglages n'a plus qu'une barre de défilement et prend toute la
  largeur, en deux colonnes sur grand écran.

## v0.5.0

À savoir avant d'installer
- La base est convertie au premier lancement : les versions précédentes ne
  pourront plus l'ouvrir. Faites une sauvegarde avant (Réglages,
  « Sauvegarder… »).

Lecture
- Surlignages : sélectionnez un passage, puis « Surligner », avec une note si
  vous voulez. Les passages sont marqués dans le texte et listés sous
  l'article. La page « Surlignages » les réunit tous et les exporte en
  Markdown. Un article surligné n'est jamais nettoyé.
- Recherches enregistrées : « Enregistrer la recherche » garde une recherche
  et ses filtres dans la barre latérale, avec son nombre de non-lus.

Veille sécurité
- Fiche d'une CVE : dans un article, un clic sur une faille citée montre si elle
  est exploitée, ses plus hauts scores, les produits touchés et tous les
  articles qui en parlent, du plus ancien au plus récent.
- Suivi des avis qui touchent vos produits : « À traiter », « Corrigé » ou « Non
  concerné », depuis le lecteur. La case « À traiter seulement » ne garde que
  le travail restant, et l'export indique où en est chaque avis.

Sources
- La santé des sources indique combien d'articles de chaque source vous avez
  lus, et propose de retirer celles que vous ne lisez jamais.

## v0.4.0

À savoir avant d'installer
- La base est convertie au premier lancement : les versions précédentes ne
  pourront plus l'ouvrir. Faites une sauvegarde avant (Réglages,
  « Sauvegarder… »).

Plus rapide
- La fenêtre ne se fige plus pendant une actualisation : les listes, les
  compteurs et les sources se lisent pendant qu'elle écrit.
- Un flux renvoyé à l'identique n'est plus relu, et seuls les nouveaux articles
  sont préparés pour la recherche.
- La liste, le filtre « Mes produits », les notifications et le compteur de
  l'icône ne parcourent plus toute la base. Le contenu des articles est rangé à
  part, ce qui rend la plupart des recherches dans la base bien plus rapides.
- Seules les sources à rafraîchir sont actualisées au lancement.

Résumés
- Un article déjà résumé l'est de nouveau tout de suite, sans redemander au
  modèle, tant que le modèle et les consignes ne changent pas.
- Le résumé du jour ne redemande pas une catégorie qui n'a pas changé.

Lecture
- L'agenda montre l'affiche de chaque série.
- Doublons : la liste garde l'article reçu en premier. Une source qui recopie un
  titre ne prend plus sa place, et lire un article ne marque lus que les
  doublons qui mènent à la même page.
- Recherche : un mot d'une ou deux lettres (« IA », « 5G ») est cherché entier,
  ce qui rend la saisie plus fluide.

Sécurité
- Une source en HTTP ne peut plus être mise en sommeil plus de 3 heures par une
  réponse falsifiée, et « Actualiser » lève cette attente. Une nouvelle adresse
  qu'elle annonce n'est proposée qu'après 24 heures.
- Aucun caractère invisible n'est envoyé au modèle qui résume.
- Les données reçues (validateurs, produits touchés, sauvegardes, SBOM) sont
  bornées avant d'être lues ou écrites.

## v0.3.0

À savoir avant d'installer
- La base est convertie au premier lancement : les versions précédentes ne
  pourront plus l'ouvrir. Faites une sauvegarde avant (Réglages,
  « Sauvegarder… »).

Lecture
- Article entier : quand un flux ne donne qu'un extrait, « Charger l'article
  entier » va chercher le texte sur la page du site, qui voit alors votre
  adresse IP. « Articles entiers », dans le menu « ⋯ » d'une source, le fait dès
  l'ouverture. Un article réservé aux abonnés reste incomplet.
- Doublons : la même annonce dans plusieurs sources ne prend plus qu'une ligne,
  avec « N sources en parlent ». La lire marque tout le groupe comme lu.
- Export d'un article ou de la liste affichée dans un fichier Markdown.
- Plus d'images reconnues dans les articles.

Sources
- Règles de tri : si une source, un mot ou une sévérité correspond, alors garder,
  marquer lu ou notifier. Elles s'appliquent aux nouveaux articles.
- Santé des sources : celles en panne, muettes, déplacées ou encore en HTTP, avec
  de quoi les corriger.
- Comptes Mastodon et Bluesky, dépôts GitLab, Codeberg, Forgejo et Gitea.

Apparence
- Dix thèmes, en clair ou en sombre, liste compacte et image de fond. L'image de
  fond n'est pas dans la sauvegarde.
- Nouvelle icône.

Corrections
- Les noms des sources sont de nouveau visibles dans la colonne de gauche.
- Les flux GitLab qui étaient refusés sont lus, et les messages sans titre
  prennent le début de leur texte.

## v0.2.0

À savoir avant d'installer
- La base est convertie au premier lancement : les versions précédentes ne
  pourront plus l'ouvrir. Faites une sauvegarde avant (Réglages,
  « Sauvegarder… »).

Nouveautés
- Résumé du jour : un texte court par catégorie sur vos non lus des dernières
  24 heures, écrit à la demande par Ollama sur ce PC ou par Claude avec votre
  clé. Avec Claude, le titre et le début des articles sont envoyés à Anthropic,
  et le nombre de demandes payantes est annoncé avant le clic. Comme tout texte
  écrit par un modèle, il peut se tromper : ouvrez l'article pour vérifier.
- Agenda : les épisodes d'animes de la semaine, à votre heure, avec une
  notification le jour des sorties que vous choisissez. Coupé par défaut ;
  activé, il demande la semaine à AniList, qui voit votre adresse IP.
- La sauvegarde garde aussi les rappels de l'agenda.

## v0.1.1

À savoir avant d'installer
- La base est convertie au premier lancement : la v0.1.0 ne pourra plus
  l'ouvrir. Faites une sauvegarde avant (Réglages, « Sauvegarder… »).
- Les images des articles ne se chargent plus d'office : un bouton du lecteur
  les charge, et un réglage permet de toujours les charger.
- Fermer la fenêtre ne quitte plus Tayori : il continue dans la zone de
  notification. Pour l'arrêter : clic droit sur son icône, « Quitter ».

Nouveautés
- Zone de notification, mots-clés suivis ou masqués, notifications par source
  ou par catégorie, lancement au démarrage de Windows sans ouvrir la fenêtre.
- Nouvelles sources : chaîne YouTube, page web sans flux, vulnérabilités
  (CISA KEV, GitHub, NVD, CERT-FR) avec les failles exploitées mises en avant.
- Produits surveillés : Tayori signale les avis qui touchent vos logiciels ou
  les dépendances d'un projet (fichier SBOM).
- Résumé d'un article à la demande, avec Ollama sur ce PC ou votre clé Claude.
  Coupé par défaut ; avec Claude, le texte de l'article est envoyé à Anthropic.
- La sauvegarde garde le contenu des articles « à lire plus tard ».

Corrections
- L'actualisation en arrière-plan ne fait plus perdre sa place dans le fil.
- « Tout marquer comme lu » ne touche que les articles affichés par la
  recherche et la période choisies.
- Une restauration interrompue n'écrit plus rien à moitié.
- Les non lus s'affichent plus vite, et la base ne grossit plus sans limite.

Sécurité et vie privée
- HTTPS essayé d'abord ; une source restée en HTTP est signalée.
- Nom générique possible auprès des sites, adresses internes mieux refusées.

## v0.1.0

- Première version installable : sources, catégories, lecteur, recherche,
  import / export OPML et sauvegarde.
- Mises à jour intégrées, signées.
