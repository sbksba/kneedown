# Kneedown — Dossier technique complet

À jour au 11 décembre 2026. Version partageable.

## Le pitch en 30 secondes

Kneedown lit le rythme de course moto comme un ingénieur de piste : temps au tour, gommes avant et arrière, chute de rythme par relais, et une carte du circuit qui rejoue la course ou la suit en direct. L'application a deux publics : les passionnés qui veulent suivre le MotoGP avec les yeux d'un ingénieur, et les pilotes amateurs qui veulent le même outil pour leurs roulages.

Tout est en Rust, de la base SQLite jusqu'au navigateur (WebAssembly). Le même code d'analyse tourne côté serveur et côté client. L'appli se livre en une seule image Docker, et une équipe peut y brancher ses propres données (CSV, JSON, GeoJSON, ou événements en direct par HTTP et WebSocket). Le code est sous licence AGPL-3.0.

En chiffres : 5 crates, environ 10 100 lignes de Rust, 49 commits conventionnels, 4 langues (FR/EN/IT/ES), 3 thèmes, 8 tracés de circuits, 6 formats de fichiers amateurs lus dans le navigateur.

Phrase d'accroche pour un entretien : « Il n'existe aucune télémétrie MotoGP publique. Kneedown reconstruit ce qu'un ingénieur voit à partir des seuls chronos officiels, puis donne le même outil aux amateurs avec le GPS de leur téléphone. »

## Vision produit

Kneedown sert deux usages qui partagent le même moteur d'analyse.

### 1. Suivre le MotoGP comme un ingénieur de course

Un ingénieur ne regarde pas le classement : il regarde le rythme. Combien un pilote perd par tour quand sa gomme arrière s'use, quel composé il a choisi, dans quel secteur il est le plus rapide. Kneedown reconstruit cette lecture à partir des données de chronométrage officielles (temps au tour, 4 secteurs, vitesse de pointe, gommes par relais), parce que la télémétrie des équipes n'est jamais publiée.

### 2. Donner aux amateurs leur propre ingénieur

Un pilote de roulage (track day) a souvent un chrono à transpondeur, un boîtier GPS (RaceBox, VBOX, AiM) ou simplement son téléphone. Il dépose son fichier, et Kneedown trouve la ligne d'arrivée et les secteurs à partir de la trace, découpe les tours, calcule le tour idéal et rejoue la session sur sa propre trace GPS. Le fichier est lu dans le navigateur et ne quitte jamais l'appareil. En roulage, le téléphone peut faire chrono en direct, et les amis au stand peuvent suivre par un lien ou un QR code.

### 3. Un conteneur pour les équipes

Le produit final est double : une web-app publique, et une image Docker auto-hébergeable dans laquelle une équipe ou un club branche ses propres chronos et ses propres loggers GPS, en import ou en direct.

### Identité

Le nom provisoire est Kneedown (le genou au sol). Le logo « Slider » représente un sabot de genou vu de dessus, en dégradé violet, rouge, orange. Le style est sombre, avec des tracés néon, de gros chiffres de chrono et des libellés monospace en majuscules. Aucun logo de marque, d'équipe ou de pilote réel. Le nom est défini à un seul endroit : `APP_NAME` dans `front/src/main.rs`.

## Tour des écrans

La web-app a six pages, choisies par un signal `page` dans le composant `App` (`front/src/main.rs`) : 0 = Analyse MotoGP, 1 = Ma journée circuit, 2 = Import, 3 = Vue stand (ouverte par un lien `/?pit=<room>`), 4 = Tableau du stand (`/?board=<id>`), 5 = Inscription d'un pilote (`/?join=<id>`). Toutes les captures du dépôt viennent de données synthétiques (`motogp-ingest demo`), jamais de résultats réels. Chaque vue existe en FR et EN, en 2D et ISO, dans `docs/screens/<vue>-<langue>.png`.

### Analyse MotoGP (page 0)

C'est l'écran de l'ingénieur. On choisit une saison, un Grand Prix et une session (la course `RAC` est présélectionnée, sinon la première session).

- **Bandeau de stats** (`StatStrip`) : les chiffres clés de la session, avec de gros chiffres de chrono.
- **Graphique des temps au tour** (`LapChart`, SVG fait main) : jusqu'à 3 pilotes à la fois, parce que les 3 premières couleurs de la palette restent distinguables pour les daltoniens. Le tour 1 et les tours annulés sont exclus. Les deux pilotes au meilleur rythme médian sont présélectionnés.
- **Tableau des relais** (stints) : pour chaque pilote et chaque run, gomme avant et arrière (badge coloré par composé), âge des pneus, nombre de tours propres, tour médian, meilleur tour, et la chute de rythme en ms par tour. Trié par rythme médian.
- **Carte du circuit en replay** (`TrackReplay`, `track_view.rs`) : les pilotes avancent sur le tracé, positionnés à partir des 4 passages aux lignes de secteur. Chaque secteur prend la couleur du pilote qui y détient le meilleur temps à cet instant.
- **Bouton Live** : bascule la carte sur le direct (`LiveMap`, `live_view.rs`).

Chaque pilote garde une couleur fixe partout (graphique, tableau, carte, live), calculée depuis son numéro : `PALETTE[n % 8]`. Avec plus de 20 pilotes et 8 teintes, deux pilotes peuvent partager une couleur, donc le numéro est toujours affiché.

### Live

La vue Live suit `/api/live/stream` en Server-Sent Events, avec repli sur un sondage de `/api/live`. Trois sources partagent la page :

| Source | Ce qu'elle donne | Comment la carte place les pilotes |
| --- | --- | --- |
| Flux public (PulseLive livetiming-lite) | Tours, dernier tour, écart au leader | Estimation : chacun avance au rythme de son dernier tour depuis son dernier passage, à 2 s près |
| Simulation (`LIVE_SOURCE=sim:<session>`) | Une session stockée rejouée comme un flux public | Idem, accéléré par `LIVE_SIM_SPEED` |
| Injecteur (données poussées) | Temps de secteurs, GPS optionnel, pneus, stands | Exact à chaque ligne, interpolé entre deux, ou point GPS réel s'il a moins de 3 s |

Entre deux mises à jour, le navigateur fait avancer chaque pilote à la vitesse `rate` (tours par ms) jusqu'à un plafond `max_distance`, puis attend la mise à jour suivante. Un pilote ne déborde donc jamais sur le tour suivant avant que les données ne le confirment.

### Vue 2D ou isométrique

Règle produit : toute vue qui montre un circuit (Analyse, Replay, Live, Journée circuit, démos du site) a le bouton 2D/ISO et une rotation par quart de tour (`MapTools`). La vue ISO est une projection 2:1 (30°) posée sur un socle lumineux fait de copies empilées et estompées du tracé. Elle ne déforme pas les distances le long du tracé, donc la position des pilotes reste juste.

### Ma journée circuit (page 1)

La page des amateurs (`trackday_view.rs`). On dépose un fichier, il est lu et analysé dans le navigateur en WebAssembly, et rien n'est envoyé au serveur.

- Formats reconnus par leur contenu, pas par leur extension : GPX, NMEA 0183, VBO (VBOX, RaceBox), CSV GPS (RaceChrono, AiM, RaceBox), listes de tours de transpondeur (Speedhive, Alfano, collées à la main).
- Résultat : tours, secteurs, meilleur tour, **tour idéal** (somme des meilleurs secteurs, avec "X s à aller chercher"), vitesse de pointe, et replay sur la propre trace GPS du pilote.
- Les sessions sont gardées sur l'appareil (`localStorage`) et exportables en fichier JSON (`StoredSession`, version 1).

### Chrono en direct en roulage

`trackday_live_view.rs` transforme le téléphone en chrono : géolocalisation du navigateur (environ 1 Hz, HTTPS obligatoire), et Wake Lock pour garder l'écran allumé. Affichage : tour en cours, secteurs, dernier et meilleur tour, et **delta** au meilleur tour au même point de la piste. On peut aussi rejouer un fichier "comme en direct" pour essayer à la maison. À la fin, la session est analysée comme un fichier et sauvegardée sur l'appareil.

### Partager avec le stand (page 3)

Option explicite : le téléphone du pilote ouvre une salle sur le serveur et y envoie un état environ chaque seconde. L'appli affiche un lien et un QR code (généré en SVG par la crate `qrcode`). Les amis qui l'ouvrent arrivent sur la Vue stand (`pit_view.rs`), qui suit `/api/pit/<room>/stream` en SSE : chrono, tours et carte du pilote. Usage type : le téléphone sur la moto en 4G, un PC au stand, tous deux sur le même serveur Kneedown (hébergé ou conteneur joignable en HTTPS). Le PC peut suivre jusqu'à 8 pilotes sur un écran (`/?pit=a,b`, ou en collant un lien). Quand le pilote enregistre, la dernière mise à jour contient toute la session : le stand peut la garder dans sa propre Ma journée circuit, la salle restant lisible 30 minutes.

### Tableau du stand et inscription par QR code (pages 4 et 5)

Pour un club ou un organisateur de roulage : le PC du stand ouvre un tableau (`POST /api/board`, qui renvoie un identifiant et une clé gardée dans le `localStorage` du PC) et affiche un grand QR code vers `/?join=<id>`. Le pilote le scanne, saisit son nom et son numéro, coche l'accord de partage de sa position GPS et de ses temps, puis démarre : son téléphone ouvre une salle comme ci-dessus et s'inscrit au tableau avec `POST /api/board/{id}/join`, en prouvant qu'il possède la salle par la clé de celle-ci. Le PC interroge `GET /api/board/{id}` toutes les 3 secondes et affiche la grille des pilotes (cartes masquées au-delà de 4). Le téléphone sert de balise : les balises GPS dédiées ne sont pas gérées pour l'instant (choix du 12 décembre 2026).

Deux façons de faire tourner le stand, car un téléphone en 4G ne peut pas joindre un PC du paddock, et le GPS du navigateur exige HTTPS (`docs/PITS.md`) : un serveur hébergé (`deploy/vps/` : l'image ghcr derrière Caddy, certificat Let's Encrypt automatique pour son domaine), ou le PC du stand derrière un tunnel HTTPS (`deploy/trackside.sh` : conteneur sur 127.0.0.1, tunnel Cloudflare rapide sans compte ou Tailscale Funnel). La variable `PUBLIC_URL`, renvoyée par `/api/config`, donne l'adresse du QR code ; l'écran du stand prévient quand il n'est joignable que depuis le PC. Les tunnels rapides de Cloudflare ne transmettent pas les Server-Sent Events : la vue stand bascule alors sur une lecture de la dernière mise à jour toutes les 2 secondes. Tableaux en mémoire, 40 pilotes et 12 h au maximum, coupés avec `PIT_SHARE=off`.

### Import (page 2)

Pour les équipes qui auto-hébergent le conteneur (`import_view.rs`) : envoi de tours en CSV ou JSON, ou d'un tracé de circuit en GeoJSON (avec option "inverser le sens" et lignes de secteur facultatives). Il faut le jeton d'import. Si le serveur n'a pas d'`IMPORT_TOKEN`, la page l'explique et renvoie vers la commande CLI.

### Thèmes

Huit thèmes au choix, dans un menu en haut à droite à côté de la langue. Tous suivent le style Aurora : cartes en verre dépoli (flou 22 px, coins de 24 px) au-dessus de trois taches de couleur qui dérivent lentement (16 s, arrêtées si le système demande moins d'animations), boutons en pilule, police Plus Jakarta Sans. Sur ordinateur, les pages sont des onglets en haut, avec le menu des thèmes (« Aurora ▾ ») et l'avatar du profil à droite. Sur téléphone, une barre d'onglets en bas remplace les onglets du haut ; la langue et le thème sont dans la page Mon profil.

- **Aurora** (par défaut) : nuit violette `#120b24`, taches violet, rose et turquoise.
- **Boréale** : vert et bleu d'aurore boréale.
- **Crépuscule** : orange et rose de coucher de soleil.
- **Abysses** : bleu profond.
- **Aube** : la version claire d'Aurora.
- **Graphite** : verre gris, couleurs de secteur classiques.
- **Volcan** : rouge lave et orange.
- **Paddock** : vert course et or.

Un thème n'est qu'un jeu de variables CSS dans `front/style.css`. Chaque variante ne donne que ses couleurs de base (fond, 3 taches, teinte du verre, 4 couleurs de secteur, gain, perte) ; `:root` (Aurora) les transforme en variables de l'app. Le thème est activé par `data-theme` sur `<html>`. Le choix vient de `?theme=`, puis de `localStorage` (`kneedown.theme`, partagé avec le site vitrine), sinon Aurora. Un id inconnu (comme les anciens `neon`, `carbon`, `swiss`, retirés en 0.5.1) donne Aurora. Un petit script dans `index.html` l'applique avant le chargement du WebAssembly pour éviter un flash. Captures : `docs/screens/theme-<id>-<langue>.png`.

### Langues

Français, anglais, italien et espagnol (l'Italie et l'Espagne sont deux grands pays de la moto). Un sélecteur en haut à droite. La langue vient de `?lang=xx`, puis de `localStorage` (`kneedown.lang`, partagé avec le site vitrine), puis de la langue du navigateur, sinon l'anglais. Ajouter une langue = un fichier `front/locales/<code>.json` et une ligne dans `LANGS` (`front/src/i18n.rs`). Une clé manquante retombe sur l'anglais, puis sur la clé elle-même.

## Architecture et flux de données

Kneedown, c'est trois programmes (une CLI, un serveur, une web-app) autour d'une bibliothèque commune sans I/O et d'un fichier SQLite.

```
  Données officielles    Flux live public     Chrono, loggers GPS     Fichier, GPS mobile
  (PDF Analysis,         (tours, écarts,      (HTTP, WebSocket)       (GPX, VBO, NMEA, CSV)
   résultats)             toutes les 2 s)             │                      │
        │                      │                      │                      │ lu sur place
        ▼                      ▼                      ▼                      │
  motogp-ingest (CLI) ──────► motogp-api (Axum) : REST, sondeur live,       │
  official, demo,             SSE, WebSocket, salles du stand,               │
  import, inject              sert la web-app                                ▼
        │                       ▲            │ SSE, JSON          Navigateur : front Leptos (WASM)
        ▼                       │ lit, sauve └──────────────────► analyse, replay, live,
  motogp.db (SQLite) ◄──────────┘                                 journée circuit, vue stand

  motogp-core : types et algorithmes sans I/O, compilés dans ingest, api et front
```

Les données officielles passent par la CLI vers SQLite ; le direct et les données poussées passent par l'API ; les fichiers amateurs ne quittent jamais le navigateur.

### Les quatre flux

1. **Données officielles (hors ligne).** `motogp-ingest official` interroge l'API de résultats, télécharge chaque PDF Analysis, le passe dans `pdftotext -bbox-layout`, le parse en `Lap`, puis `replace_session` l'écrit dans SQLite. Le navigateur lit ensuite `/api/seasons/{year}/events`, `/api/sessions/{id}/laps`, `/stints` (calculé à la volée par `build_stints`) et `/track` (tracé + lignes de secteur).
2. **Direct public.** Une tâche tokio sonde le flux live toutes les 2 s (30 s quand rien ne tourne). `LiveTracker` détecte les passages de ligne. Le navigateur reçoit un `LiveSnapshot` en SSE et anime les pilotes entre deux instantanés.
3. **Données poussées.** Un chrono, un logger ou `motogp-ingest inject` envoie des `LiveEvent` en JSON, tableau ou NDJSON, par `POST /api/live/events` ou WebSocket `/api/live/ingest`, avec le jeton. `PushSession::apply` met l'état à jour, un canal `watch` réveille les flux SSE, et pendant 30 min ces données remplacent le flux public. `POST /api/live/save` archive la session en base.
4. **Amateurs.** Le fichier est lu par le navigateur, `trackday::parse` puis `analyse` tournent en WASM, et le résultat est gardé en `localStorage`. En chrono live, la géolocalisation alimente `LiveRun::push`. Seul le partage au stand, s'il est activé, envoie un `PitUpdate` par seconde à `POST /api/pit/{room}` ; les amis le reçoivent par `GET /api/pit/{room}/stream`.

### Les routes de l'API

| Route | Méthode | Rôle | Jeton |
| --- | --- | --- | --- |
| `/api/health`, `/api/config` | GET | Santé ; version, imports actifs, partage actif | Non |
| `/api/seasons`, `/api/seasons/{year}/events` | GET | Saisons, événements et sessions | Non |
| `/api/sessions/{id}/laps`, `/stints`, `/track` | GET | Tours, relais calculés, tracé du circuit | Non |
| `/api/sessions/{id}` | DELETE | Supprimer une session | Oui |
| `/api/circuits`, `/api/circuits/{event}` | GET, PUT | Lister, lire, importer un tracé | PUT : oui |
| `/api/import`, `/api/import/csv` | POST | Importer des tours en JSON ou CSV | Oui |
| `/api/live`, `/api/live/stream` | GET | Instantané live, flux SSE | Non |
| `/api/live/events`, `/api/live/ingest` | POST, WebSocket | Ingestion live | Oui |
| `/api/live/save` | POST | Archiver la session poussée | Oui |
| `/api/pit`, `/api/pit/{room}`, `/api/pit/{room}/stream` | POST, GET, DELETE, GET | Ouvrir une salle, publier, lire, fermer, suivre en SSE | Clé de salle pour écrire |
| `/api/board`, `/api/board/{board}`, `/api/board/{board}/join`, `/api/board/{board}/riders/{room}` | POST, GET, POST, DELETE | Ouvrir un tableau du stand, le lire, s'y inscrire, retirer un pilote | Clé de salle pour s'inscrire, clé du tableau pour retirer |

Tout le reste est servi comme fichier statique depuis la web-app compilée. Corps de requête limité à 30 Mo (une saison entière en JSON tient largement dedans).

## Le code, crate par crate

Le dépôt est un workspace Cargo (edition 2024, resolver 3) de 5 crates. Le profil release active LTO et `opt-level = "s"` pour garder un WASM léger. Une règle structure tout : `motogp-core` ne fait aucune entrée/sortie, donc il compile vers `wasm32` et le même code tourne sur le serveur et dans le navigateur.

| Crate | Rôle | Lignes | Dépend de |
| --- | --- | --- | --- |
| `crates/core` (motogp-core) | Types, analyse, géométrie, replay, live, parseurs amateurs | \~3 400 | serde uniquement |
| `crates/store` (motogp-store) | Schéma SQLite, lectures/écritures, formats d'import | \~830 | core, rusqlite |
| `crates/ingest` (motogp-ingest) | CLI : données officielles, import, démo, injecteur live | \~1 430 | core, store, reqwest, clap, regex |
| `crates/api` (motogp-api) | Serveur Axum : routes, SSE, WebSocket, salles du stand | \~1 790 | core, store, axum, tokio |
| `front` (motogp-front) | Web-app Leptos en WebAssembly | \~2 670 | core, leptos, gloo-net, web-sys, qrcode |

### crates/core : le cœur sans I/O

- **`lib.rs`** : le type central `Lap` (pilote, numéro de tour, temps, 4 secteurs, vitesse de pointe, gommes avant/arrière et leur âge, numéro de run, drapeaux `is_cancelled` et `is_pit`), plus `EventSummary`, `SessionRef`, et les utilitaires `fmt_lap` (113523 → `1'53.523`) et `parse_time_ms`.
- **`stints.rs`** : `build_stints` regroupe les tours par pilote puis par run, et calcule tour médian, meilleur tour et chute de rythme. Détail dans la section Algorithmes.
- **`track.rs`** : `Track`, un circuit sous forme de polyligne fermée en mètres, avec distances cumulées. Projection WGS84 → mètres (`from_lon_lat`, `to_xy`, `to_lon_lat`), `project` (point GPS → fraction du tour + distance au tracé), `point_at` (fraction → point), `slice` (morceau de tracé pour dessiner un secteur), `bounds`.
- **`replay.rs`** : `estimate_splits` (où sont les lignes de secteur), `build_timelines` (les passages de chaque pilote), `RiderTimeline::distance_at` (position à un instant), `best_sectors_until` (meilleur temps par secteur à un instant, pour colorer la carte).
- **`live.rs`** : le flux public. `LiveTracker` détecte les passages de ligne quand le compteur de tours monte, `estimate_distances` place les pilotes. Définit aussi le format commun envoyé au navigateur, `LiveSnapshot` / `LiveRiderView`, quelle que soit la source.
- **`push.rs`** : le protocole des données poussées. L'enum `LiveEvent` (taguée par `type` en JSON) a 7 variantes : `session`, `rider`, `sector`, `position`, `pit`, `tyres`, `end`. `PushSession::apply` applique un événement, `snapshot` produit l'état à afficher, `events_from_laps` transforme des tours stockés en événements (pour l'injecteur).
- **`trackday.rs`** (le plus gros module, 1 169 lignes) : les parseurs amateurs (`parse` détecte le format), l'analyse (`analyse` : ligne d'arrivée, découpage, secteurs), et `StoredSession`, le format de sauvegarde sur l'appareil.
- **`trackday_live.rs`** : `LiveRun`, le chrono en direct qui reçoit les points GPS un par un et calcule tour, secteurs et delta.
- **`pit.rs`** : les types du partage avec le stand, `PitUpdate` et `PitRoom`, et les durées de vie (30 min sans mise à jour, 12 h maximum).

### crates/store : la base SQLite

- **`lib.rs`** : 4 tables, `events`, `sessions`, `laps` (une ligne par tour, secteurs en colonnes `s1_ms`..`s4_ms`), `circuits` (tracé GeoJSON, lignes de secteur, note). Ouverture en WAL avec clés étrangères, ou en lecture seule pour un déploiement public. `replace_session` remplace une session entière, ce qui rend les imports idempotents.
- **`import.rs`** : formats d'import des équipes. JSON `{event, session, laps}` dans la forme renvoyée par l'API, ou CSV une ligne par tour avec des temps en `1'53.456`, `113.456` s ou `113456` ms. Validation et rapport d'import (`ImportReport`). La référence est `docs/IMPORT.md`.
- **`geo.rs`** : lecture des tracés GeoJSON (LineString, Feature ou FeatureCollection), inversion du sens si demandé, pour que tout tracé stocké parte de la ligne d'arrivée dans le sens de course.

### crates/ingest : la CLI

Sous-commandes `clap` : `demo` (saison synthétique, sans réseau), `official` (API de résultats + PDF Analysis, par défaut les sessions RAC et SPR), `import`, `circuit`, `delete`, `parse-pdf` (débogage), `inject`, `trackday` (analyser ou stocker un fichier amateur).

- **`pdf.rs`** : le parseur du PDF Analysis de Dorna. Il appelle `pdftotext -bbox-layout` (poppler), qui donne chaque mot avec ses coordonnées. Le PDF est en deux colonnes : le code reconstruit les lignes de texte par colonne, filtre le bruit (en-têtes, mentions légales) par regex, puis passe une petite machine à états : en-tête pilote, en-tête de run (gommes), âge des pneus, lignes de tour (`numéro, temps, [*] annulé, [P] stand, T1..T4, vitesse`). Les formats de ligne suivent le parseur pdfplumber de pymotogp (MIT).
- **`pulselive.rs`** : client HTTP bloquant pour l'API de résultats derrière motogp.com. API non officielle, qui peut changer sans préavis.
- **`inject.rs`** : pousse des événements live vers une API en marche. Soit en rejouant une session stockée ou un CSV "comme maintenant" (`--speed`, et `--gps-every-ms` pour simuler des points GPS), soit en relayant du NDJSON lu sur l'entrée standard (`my-logger | motogp-ingest inject --stdin`).
- **`fixtures.rs`** : générateur de données de démo avec une graine fixe (`StdRng`) et une loi normale (`rand_distr`). Pilotes fictifs ("Rider A"…), chacun avec un écart au plus rapide et une chute de rythme propres.

### crates/api : le serveur

- **`main.rs`** : le routeur Axum, l'état partagé `AppState` (connexion SQLite derrière un `Arc<Mutex>`, circuits, état live, état poussé, salles du stand, jeton), la configuration par variables d'environnement, et 11 tests d'intégration. Il sert aussi la web-app compilée (`ServeDir` sur `STATIC_DIR`), donc un seul service fait tout.
- **`circuits.rs`** : charge les tracés fournis (`circuits/*.geojson` + `index.json`). Un tracé importé en base remplace celui fourni.
- **`live.rs`** : le sondeur du flux public (toutes les 2 s si une session tourne, toutes les 30 s sinon), `parse_feed`, et `simulate_feed` qui fabrique un faux flux public depuis une session stockée.
- **`push.rs`** : réception des événements (HTTP `POST /api/live/events` ou WebSocket `/api/live/ingest`), diffusion SSE (`/api/live/stream`) via un canal `tokio::sync::watch`, sauvegarde (`/api/live/save`). Contient `Clock`, qui recale l'horloge de session de l'injecteur sur l'heure murale.
- **`pit.rs`** : les salles du stand en mémoire (`HashMap` derrière un `Mutex`), identifiants aléatoires de 128 bits en base32, clé d'écriture vérifiée en temps constant.

### front : la web-app Leptos

Leptos en rendu client (CSR), compilé par trunk. État réactif avec `signal`, `Memo`, `Effect` et `LocalResource` pour les appels API.

| Fichier | Contenu |
| --- | --- |
| `main.rs` | `App`, navigation, `LapChart`, tableau des relais, `StatStrip`, `MapTools`, logo, `APP_NAME`, palette des pilotes |
| `track_view.rs` | Carte SVG, projection 2D/ISO et rotation, `TrackReplay` |
| `live_view.rs` | `LiveMap` : SSE, animation entre deux instantanés |
| `trackday_view.rs` | Ma journée circuit : lecture du fichier, analyse WASM, `localStorage`, export |
| `trackday_live_view.rs` | Chrono en direct : géolocalisation, Wake Lock, partage au stand, QR code |
| `pit_view.rs` | Vue stand d'un ami, tableau du stand (QR code) et page d'inscription du pilote |
| `import_view.rs` | Page Import |
| `i18n.rs` | Traductions, sélecteur de langue |

Le style (`front/style.css`) partage ses jetons de design avec le site vitrine (`site/theme.css`) : Plus Jakarta Sans auto-hébergée, thèmes de la famille Aurora (`front/src/theme.rs` pour le menu et la mémorisation).

### site : le site vitrine

`site/` est un site statique sans étape de build (HTML, CSS, JS) : présentation animée, captures par vue et par langue, démos de circuit 2D/ISO, section tarifs. `site/tracks.js` est généré depuis `circuits/*.geojson`. Il est publié sur GitHub Pages par `.github/workflows/pages.yml`.

## Algorithmes clés

Sept algorithmes portent l'appli. Tous sont dans `motogp-core`, testés unitairement, et tournent aussi bien sur le serveur que dans le navigateur.

### 1. Relais et chute de rythme (`stints.rs`)

1. Trier les tours par (pilote, numéro de tour).
2. Couper en groupes : un nouveau groupe commence quand le pilote change, quand le numéro de run change (ou, sans numéro de run, quand la paire de gommes change), ou après un tour au stand.
3. Dans chaque groupe, écarter le premier tour (départ arrêté ou tour de sortie), les tours annulés, les tours au stand et les tours sans temps.
4. Écarter les incidents : tout tour plus lent que 1,02 × la médiane (`OUTLIER_FACTOR`, environ 2,3 s sur un tour en 1'54). Ce qui reste = les tours propres.
5. Chute de rythme = pente des moindres carrés du temps au tour en fonction du numéro de tour, sur les tours propres (au moins 3 points).

```latex
\text{pente} = \frac{\sum_i (x_i - \bar{x})(y_i - \bar{y})}{\sum_i (x_i - \bar{x})^2}
```

Où x est le numéro de tour et y le temps en ms. Une pente de +50 veut dire que le pilote perd 50 ms par tour : c'est l'usure du pneu lue dans le chrono. Pourquoi la médiane et pas la moyenne : un seul tour avec une sortie de piste ferait dériver la moyenne, pas la médiane.

### 2. Lignes de secteur et interpolation du replay (`replay.rs`)

Problème : aucune position GPS publique, et la position réelle des 4 lignes de chronométrage n'est pas publiée.

- **Où sont les lignes** (`estimate_splits`) : on prend le tour complet le plus rapide (hors tour 1 et tours annulés) et on place chaque ligne en proportion du temps cumulé. Si S1 = 20 s sur un tour de 100 s, la ligne 1 est à 20 % de la longueur. C'est une approximation : un secteur avec une longue ligne droite est plus rapide par mètre. Sans tour complet, lignes égales à 25/50/75 %.
- **Les passages** (`build_timelines`) : pour chaque pilote, une liste de points (temps depuis le départ en ms, distance en tours). Chaque secteur terminé ajoute un point. Exemple : après le secteur 2 du tour 3, la distance vaut 2 + 0,5. Si les secteurs manquent ou ne totalisent pas le temps au tour à 50 ms près, le temps du tour est réparti selon les lignes estimées.
- **La position à l'instant t** (`distance_at`) : recherche binaire (`partition_point`) du dernier passage avant t, puis interpolation linéaire jusqu'au suivant, donc vitesse constante entre deux lignes. Exact sur chaque ligne, faux de quelques dizaines de mètres entre deux. Après le dernier passage, le pilote reste sur place (arrivé ou abandon).
- **Sur la carte** : la fraction de tour devient un point par `Track::point_at`, qui marche le long de la polyligne par distance cumulée (recherche binaire puis interpolation dans le segment).
- **Couleur des secteurs** (`best_sectors_until`) : un secteur ne compte qu'une fois franchi à l'instant t. L'indice du passage du secteur k au tour n est 4 × (n − 1) + k + 1.

### 3. Estimation live depuis le flux public (`live.rs`)

Le flux public ne donne ni secteurs ni position, seulement (position, tours faits, dernier tour, écart au leader), sondé toutes les 2 s.

- **Passage de ligne** : quand le compteur de tours d'un pilote monte entre deux sondages, il vient de passer la ligne (à un sondage près). S'il baisse, c'est une nouvelle session.
- **Affinage par l'écart** : un pilote dans le même tour que le leader a passé la ligne `écart` ms après lui. Si les deux compteurs montent dans le même sondage, l'heure du suiveur = heure du leader + écart, plus précis que l'heure du sondage.
- **Position** : tours faits + (temps depuis le passage × échelle de temps / dernier tour), plafonnée à 0,98 tour (`MAX_LAP_FRACTION`) pour ne jamais entrer dans le tour suivant avant que le flux le confirme.
- **Pilotes dont on n'a pas vu le passage** : placés derrière le leader à distance = écart / dernier tour du leader.

### 4. Données poussées : secteurs + GPS (`push.rs`)

Avec un injecteur, on a les temps de secteur en direct, et parfois le GPS.

- **Par le chrono** : depuis la dernière ligne franchie, le pilote avance vers la ligne suivante à l'allure de son dernier temps dans ce secteur (30 s par défaut), plafonné à 98 % du secteur.
- **Par le GPS** : un point est projeté sur le tracé (`Track::project`). Il est ignoré s'il est à plus de 60 m de la piste (stand, paddock) ou s'il a plus de 3 s. La fraction GPS est raccrochée au bon tour en la comparant à l'estimation chrono (à ±0,5 tour près). Avec une vitesse, l'avance = v / 3,6 / 1000 / longueur du tour, en tours par ms.
- **Classement et écarts** : tri par distance, puis à égalité par qui a franchi sa dernière ligne en premier. L'écart = temps entre le passage du leader et celui du pilote à la dernière ligne du pilote.
- **Horloge** (`Clock`, api) : l'injecteur envoie un temps de session. Le serveur mesure le rapport temps de session / temps mural (moyenne glissante 0,7/0,3, borné entre 0,05 et 200), ce qui anime aussi bien un direct (×1) qu'un replay à ×10. L'extrapolation est limitée à 10 s après le dernier événement.

### 5. Trouver la ligne d'arrivée dans une trace GPS (`trackday.rs`)

Un fichier amateur n'a souvent ni ligne d'arrivée ni nom de circuit. L'idée : la ligne est l'endroit que le pilote franchit le plus souvent dans le même sens.

1. Projeter les points en mètres autour du premier point (équirectangulaire, largement assez précis sur quelques km). Calculer la vitesse depuis les positions si le fichier ne la donne pas.
2. Garder les points à plus de 40 km/h. Moins de 50 points rapides = erreur `NeverFast`.
3. Une « porte » (`Gate`) = un point + la direction de la trajectoire, mesurée entre les points i−3 et i+3. Largeur : 30 m de chaque côté.
4. Franchissement (`crossings`) : pour chaque segment \[a, b\], on calcule la distance signée de a et b le long de la direction de la porte. Si elle passe de négatif à positif, c'est un passage en avant. On interpole l'instant exact, on rejette si l'écart latéral dépasse 30 m ou si le segment fait plus de 150 m (trou GPS), et on impose un minimum de 20 s entre deux passages.
5. Tester environ 80 portes candidates réparties sur les points rapides. Garder celle qui a le plus de passages, à égalité la plus rapide (une ligne droite).
6. Si le fichier fournit des marques de tour (balises AiM, colonne lap), on les utilise directement.

### 6. Découpage en tours, secteurs et tour idéal (`trackday.rs`)

- **Tours** : un tour = l'intervalle entre deux passages. Un tour plus court que 0,6 × la médiane est ignoré avec un avertissement (bruit GPS près de la ligne).
- **Tour de référence** : le plus rapide des tours valides. Sa trace devient le tracé du circuit. Moins de 300 m = erreur `ShortLap`.
- **Secteurs** : 3 portes placées à 25, 50 et 75 % de la longueur du tour de référence. Pour chaque tour, on cherche le premier passage de chaque porte dans l'ordre.
- **Tours lents** : un tour à plus de 1,35 × la médiane est marqué « stand » (arrêt, drapeau rouge, trafic) et sort de l'analyse de rythme. Un nouveau run commence après chaque tour au stand.
- **Tour idéal** : somme des meilleurs temps de chaque secteur, tous tours confondus. L'écran affiche l'écart au meilleur tour réel (« X s à aller chercher »).
- **Même circuit ?** (`same_circuit`) : deux sessions sont sur le même circuit si leurs lignes d'arrivée sont à moins de 150 m et leurs longueurs de tour à moins de 3 %.

### 7. Chrono live et delta au meilleur tour (`trackday_live.rs`)

`LiveRun` reçoit les points un par un.

- **Ligne d'arrivée** : si une session sauvegardée a sa ligne à moins de 3 km, on la réutilise dès le premier point. Sinon on relance l'analyse fichier (algorithme 5) tous les 10 points jusqu'à la trouver, puis on chronomètre rétroactivement les tours déjà roulés.
- **À chaque point** : on teste seulement le dernier segment contre la porte d'arrivée puis contre la prochaine porte de secteur. Coût constant par point.
- **Delta** : on cherche le point le plus proche du pilote sur la trace du meilleur tour, par projection sur chaque segment. On ne cherche qu'en avant de la dernière correspondance, dans une fenêtre d'un quart de tour, pour qu'une portion voisine de la piste (une épingle) ne vole jamais la correspondance. Rejet si on est à plus de 50 m. Ensuite :

```latex
\Delta = (t_{\text{maintenant}} - t_{\text{début du tour}}) - (t_{\text{best au même point}} - t_{\text{début du best}})
```

Négatif = en avance sur le meilleur tour. C'est un delta à distance égale, comme sur un vrai chrono GPS, pas à temps égal.

## Sources de données et leurs limites

Il n'existe aucune télémétrie MotoGP publique : Kneedown travaille uniquement à partir du chronométrage, et le dit à l'écran.

| Source | Ce qu'elle apporte | Limites |
| --- | --- | --- |
| API de résultats derrière motogp.com (PulseLive, `api.motogp.pulselive.com/motogp/v1`) | Calendrier, événements, sessions | Non officielle : endpoints et champs peuvent changer sans préavis |
| PDF « Analysis » de Dorna (un par session) | Chaque tour de chaque pilote, 4 secteurs, vitesse de pointe, gommes avant/arrière et leur âge par run | Format PDF en 2 colonnes, variantes selon les saisons ; parseur pas encore vérifié sur de vrais PDF de plusieurs saisons ; nécessite `pdftotext` (poppler) |
| Flux live public (`timing-gateway/livetiming-lite`) | Position, tours, dernier tour, écart au leader | Pas de secteurs, pas de position sur la piste : positions estimées à 2 s près ; jamais testé pendant une vraie session |
| Tracés de circuits ([bacinger/f1-circuits](https://github.com/bacinger/f1-circuits), MIT) | 8 tracés partagés avec la F1 (Autriche, Catalogne, Silverstone, Mugello, Sepang, Portimão, Lusail, COTA) | Ligne d'arrivée, sens et lignes de secteur non publiés, donc approximés ; circuits propres au MotoGP absents |
| Fichiers amateurs (GPX, NMEA, VBO, CSV GPS, listes de tours) | Trace GPS réelle du pilote | Un téléphone donne environ 1 point par seconde, donc des temps justes à quelques dixièmes ; parseurs pas encore vérifiés sur de vrais exports de chaque marque |
| Injecteur (votre chrono, vos loggers) | Secteurs en direct, GPS réel | Pas encore testé avec un vrai système de chrono ou logger |

**Droits.** Les données appartiennent à Dorna. Le projet est non officiel, sans lien avec MotoGP, Dorna, aucune équipe ni aucun pilote. Toutes les captures et la démo utilisent des données synthétiques avec des pilotes fictifs. Pas de logos de marques ni de photos de vrais pilotes. Les vues MotoGP restent gratuites et non commerciales.

**Réseau.** L'environnement de développement cloud bloquait l'accès à l'API PulseLive et aux PDF : l'ingestion réelle se lance sur une machine locale. C'est pour ça que la commande `demo` existe.

## Décisions et compromis

Chaque décision ci-dessous a une alternative écartée. C'est la partie la plus utile en entretien.

| Décision | Alternative écartée | Pourquoi |
| --- | --- | --- |
| Rust partout, du serveur au navigateur | Back en Rust ou Go, front en TypeScript/React | Un seul langage et surtout un seul code d'analyse (`motogp-core`) partagé entre serveur et WASM : aucun risque que le navigateur et le serveur calculent différemment |
| `motogp-core` sans aucune I/O | Logique mélangée aux handlers HTTP | Compile en `wasm32`, testable sans base ni réseau, réutilisable par la CLI, l'API et le front |
| SQLite (un fichier) | PostgreSQL | Un seul conteneur, zéro service à côté ; lecture seule possible pour un déploiement public ; WAL pour lire pendant un import |
| Leptos CSR + trunk | Leptos SSR, Yew, Dioxus | Rendu client simple à servir en fichiers statiques par l'API ; signaux fins pour une carte animée |
| Graphique SVG fait main | Bibliothèque de graphiques JS | Pas de dépendance JS, contrôle total du style néon et des couleurs par pilote |
| Pas de comptes en V1, sessions amateurs dans le navigateur (`localStorage`) + export fichier | Comptes et stockage serveur | Une trace GPS est une donnée personnelle (elle dit où et quand vous étiez) ; zéro donnée à protéger côté serveur ; zéro friction pour essayer |
| Analyse des fichiers amateurs en WASM, dans le navigateur | Upload et analyse côté serveur | Le fichier ne quitte jamais l'appareil ; le serveur ne paie aucun calcul |
| Partage au stand par relais serveur | Pair-à-pair WebRTC, ou « serveur dans l'appli » | Une page web ne peut pas être un serveur ; WebRTC demande un serveur de signalisation et un relais TURN sur la 4G, donc un serveur quand même ; le relais en mémoire est plus simple et plus fiable |
| Salles du stand en mémoire, éphémères | Stockage en base | Rien n'est gardé : ni base, ni logs ; fin à l'arrêt du partage, après 30 min sans mise à jour ou 12 h au plus |
| SSE pour diffuser vers les navigateurs | WebSocket partout | Diffusion à sens unique, reconnexion automatique du navigateur, passe les proxys HTTP ; le WebSocket est gardé pour l'ingestion à haut débit (GPS à 10 Hz pour une grille entière) |
| Positions estimées, affichées comme telles | Ne montrer aucune carte | Exact à chaque ligne de chrono, interpolé entre deux, et l'interface explique la méthode |
| Parseur PDF via `pdftotext -bbox-layout` | Une crate PDF pure Rust | Les coordonnées des mots sont nécessaires pour séparer les 2 colonnes ; poppler est fiable et déjà dans l'image Docker |
| Imports fermés sans `IMPORT_TOKEN` (16 caractères minimum), comparaison en temps constant | Imports ouverts | Un serveur public ne doit pas accepter d'écritures par défaut ; le temps constant évite de deviner le jeton par mesure de temps |
| Licence AGPL-3.0-or-later | MIT | Quiconque fait tourner une version modifiée comme service réseau doit en publier le code : protège le projet contre une reprise fermée en SaaS, tout en gardant l'auto-hébergement gratuit |
| Données poussées prioritaires sur le flux public pendant 30 min | Mélanger les deux sources | Une équipe qui pousse ses données veut voir les siennes, pas un flux public moins précis |
| Couleur fixe par numéro de pilote | Couleur par rang | Un pilote garde la même couleur dans le graphique, le tableau, la carte et le live |
| Max 3 pilotes sur le graphique | Tous les pilotes | Les 3 premières couleurs restent distinguables pour les daltoniens |

**Sécurité du partage au stand.** Identifiant de salle et clé d'écriture de 128 bits aléatoires (`getrandom`), en base32. Seul le téléphone du pilote a la clé (en-tête `x-pit-key`). Limites : 500 salles à la fois, 256 Ko par mise à jour, une mise à jour toutes les 200 ms au plus. Désactivable avec `PIT_SHARE=off`.

## Déploiement, CI et tests

### Image Docker ou Podman

Un `Dockerfile` en deux étapes, qui marche aussi tel quel avec Podman. L'étape de build (`docker.io/library/rust:1-slim`) installe la cible `wasm32-unknown-unknown`, trunk, et `wasm-bindgen-cli` à la version exacte lue dans `Cargo.lock` (sinon le WASM et sa colle JS ne correspondent pas). Elle compile `motogp-api` et `motogp-ingest` en release, puis la web-app. L'étape finale (`docker.io/library/debian:stable-slim`) n'emporte que les deux binaires, la web-app compilée, les tracés, les exemples, et `poppler-utils` pour le parseur PDF. Elle tourne avec un utilisateur système non root (uid 10001) et garde la base dans le volume `/data`.

```bash
docker compose up -d --build   # puis http://localhost:8000, données de démo au premier démarrage
podman compose up -d --build   # pareil avec Podman, y compris sans root
```

Pour Podman : les images de base ont leur nom complet (`docker.io/...`) et l'image locale s'appelle `localhost/motogp-stints`, donc aucun réglage des noms courts n'est nécessaire. Le volume nommé marche sans rien faire. Pour un dossier de l'hôte, il faut `:Z` (étiquette SELinux, Fedora) et, sans root, `podman unshare chown 10001:10001 data`. Podman sans root n'a pas de démon qui relance les conteneurs : `docker/quadlet/` fournit un service systemd utilisateur (Quadlet) pour démarrer Kneedown au boot. Le serveur s'arrête tout de suite sur SIGTERM (`docker stop` ou `podman stop`) : il n'attend pas la fin des flux live, qui ne se terminent jamais d'eux-mêmes.

| Variable | Défaut | Rôle |
| --- | --- | --- |
| `MOTOGP_DB` | `/data/motogp.db` | Fichier SQLite |
| `READ_ONLY` | `false` | Base en lecture seule, imports impossibles |
| `IMPORT_TOKEN` | vide | Active imports et ingestion live (16 caractères minimum) |
| `LIVE_SOURCE` | `pulselive` | `pulselive`, `off`, ou `sim:<session>` |
| `LIVE_SIM_SPEED` | 1 | Vitesse de la simulation |
| `PIT_SHARE` | activé | `off` désactive le partage au stand |
| `SEED_DEMO` | `false` (`true` dans compose) | Charge la démo au premier démarrage |
| `SEED_TRIBUTE` | `false` (`true` dans compose) | Télécharge au premier démarrage la dernière course de Marc Márquez (Valence 2026) depuis les résultats officiels, sur la machine de l'utilisateur ; l'app s'ouvre dessus avec une ligne d'hommage. Le tracé du circuit Ricardo Tormo, absent des tracés fournis, vient d'OpenStreetMap de la même façon (`crates/ingest/src/osm.rs` : raceways de la zone via l'API Overpass, boucle dont la longueur est la plus proche de 4 005 m, sens antihoraire, ligne d'arrivée estimée au milieu de la ligne droite principale ; © contributeurs OpenStreetMap, ODbL) |
| `STATIC_DIR`, `CIRCUITS_DIR`, `PORT` | `/app/static`, `/app/circuits`, 8000 | Emplacements et port |

### Intégration continue

`.github/workflows/ci.yml`, à chaque push sur main ou dev et chaque pull request, en 4 jobs :

1. **Format, lint, tests** : `cargo fmt --check`, Clippy en `-D warnings` sur les crates serveur et sur le front en cible `wasm32`, puis `cargo test` sur tout le workspace sauf le front.
2. **Build de la web-app** : `trunk build --release`, résultat publié en artefact 7 jours.
3. **Image Docker** (après le job 1) : build avec cache GitHub Actions, puis smoke test : démarrer le conteneur avec la démo, attendre que `/api/seasons` réponde, vérifier que la page contient `<title>Kneedown`.
4. **Image Podman** (après le job 1) : même build et même smoke test avec `podman build` et `podman run`, pour garder la compatibilité.

`.github/workflows/release.yml` publie l'image sur `ghcr.io/sbksba/kneedown` à chaque tag `v*` : un build natif par architecture (amd64 sur `ubuntu-24.04`, arm64 sur `ubuntu-24.04-arm`, sans émulation), poussé par empreinte, puis une liste de manifestes avec les tags `X.Y.Z`, `X.Y` et `latest`. On peut aussi le lancer à la main pour un tag existant.

`.github/workflows/pages.yml` publie `site/` sur GitHub Pages quand le site change (réglage requis : Pages > Source = GitHub Actions). Dependabot surveille les dépendances.

### Tests

50 tests automatiques, sans réseau ni fichier externe :

| Zone | Tests | Ce qui est vérifié |
| --- | --- | --- |
| `core` | 25 | Format des temps, relais et exclusion des incidents, géométrie (fermeture de boucle, projection GPS à 3 m), replay exact aux lignes, estimation live, événements poussés, parseurs amateurs (GPX, NMEA, VBO, CSV GPS, listes de tours) sur un ovale synthétique à 10 Hz, chrono live et delta proche de zéro sur des tours identiques |
| `api` | 16 | Imports refusés sans jeton, import CSV puis lecture puis suppression, circuit importé prioritaire, relais et routes, flux live poussé et sauvegarde, salles du stand jusqu'à fermeture, partage désactivable, identifiants longs et sûrs en URL |
| `store` | 6 | Formats d'import et validation, GeoJSON |
| `ingest` | 3 | Parseur PDF sur des lignes types |

Les tests d'API utilisent une base SQLite en mémoire et appellent le routeur Axum directement avec `tower::ServiceExt::oneshot`, sans ouvrir de port.

### Historique Git

49 commits conventionnels (`feat(core)`, `feat(api)`, `docs`, `ci`, `build(docker)`…), dans l'ordre de construction : modèle de tour, replay, géométrie, live, protocole poussé, parseurs amateurs, store, CLI, circuits, API, front, Docker, CI, docs, site, chrono live, partage au stand, thèmes, italien et espagnol. Le dépôt a README, CONTRIBUTING, SECURITY, CHANGELOG, THIRD\_PARTY\_NOTICES, modèles d'issues et de pull request.

## Roadmap et modèle économique

### Ce qui est fait

- [x] Ingestion, API des relais, graphique des temps, tableau des relais
- [x] Carte : replay avec meilleur pilote par secteur, positions live estimées
- [x] Injection live : secteurs et GPS par HTTP et WebSocket, diffusion SSE
- [x] Application installable (PWA) : manifeste, icônes, service worker hors ligne (`front/sw.js`, jamais de cache pour le direct, les salles et les tableaux du stand) ; adresse du serveur configurable (`api()` dans `front/src/main.rs`, clé `kneedown.server`) pour une future coque native Tauri 2 (GPS en arrière-plan, Bluetooth), voir `docs/MOBILE.md`
- [x] Vue isométrique sur toutes les cartes
- [x] Ma journée circuit : fichiers amateurs analysés dans le navigateur
- [x] Chrono live avec le GPS du téléphone
- [x] Partage avec le stand (lien ou QR code)
- [x] Français, anglais, italien et espagnol
- [x] Huit thèmes Aurora (0.5.1), à la place de Néon paddock, Carbone et Suisse minimal

### Ce qui reste à vérifier ou construire

- [ ] Parseur PDF vérifié sur de vrais PDF Analysis de plusieurs saisons
- [ ] Ligne d'arrivée et sens vérifiés pour chaque tracé ; circuits propres au MotoGP ajoutés
- [ ] **Plus de circuits, ajout et export** (pour plus tard) : aujourd'hui 8 tracés partagés avec la F1 sont fournis. Les circuits propres au MotoGP (Jerez, Assen, Misano…) et ceux de track day viennent pour l'instant des traces GPS (`motogp-ingest trackday --save`, ou le tracé du meilleur tour en session amateur). Objectif : l'équipe Kneedown ajoute et exporte d'autres tracés, et la communauté peut aussi partager les siens (tracé GeoJSON, ligne d'arrivée et secteurs), réutilisables par tous.
- [ ] Mode live vérifié pendant une vraie session
- [ ] Parseurs amateurs vérifiés sur de vrais exports (RaceChrono, AiM, RaceBox, VBOX, Speedhive)
- [ ] **Loggers GPS Bluetooth** (RaceBox et autres) via Web Bluetooth. Frein : Web Bluetooth marche dans Chrome et Edge (ordinateur et Android) mais pas dans Safari, Firefox ni sur iOS ; RaceBox ne publie pas son protocole BLE sur son site ; les loggers NMEA en Bluetooth Classic sont hors de portée des navigateurs.
- [ ] **Top 100 public par circuit** (V2)
- [ ] Plus de langues

### V2 : le top 100 par circuit

La V1 garde déjà ce qu'il faudra pour un classement, dans chaque session et chaque export : la ligne d'arrivée et la longueur du tour (l'identité du circuit, comparable avec `same_circuit`) et la trace GPS du meilleur tour. Cette trace permettra au serveur de vérifier un temps soumis : la boucle doit se fermer à la bonne longueur, à des vitesses plausibles. Il faudra en plus un serveur avec comptes ou soumissions vérifiées, de la modération, et un stockage des traces, qui sont des données personnelles. Les listes de tours sans GPS ne pourront pas être vérifiées.

### Offres (indicatives, pas encore validées)

Le site présente 4 offres. Les vues MotoGP restent gratuites et non commerciales, et le code reste open source.

| Offre | Pour qui | Contenu |
| --- | --- | --- |
| Paddock (0 €) | Tout le monde | Toutes les séances MotoGP, analyse de roulage dans le navigateur, sessions sur l'appareil, 2D/ISO, FR/EN/IT/ES |
| Pilote Pro (mensuel ou annuel) | Pilotes amateurs | Synchro cloud, historique illimité et progression par circuit, comparaison avec les amis, top 100 public |
| Club | Écoles de pilotage, clubs, organisateurs | Page d'événement, résultats transpondeur du plateau, vue coaching élève/moniteur, couleurs du club |
| Équipe (sur devis) | Équipes qui auto-hébergent | Auto-hébergement gratuit (AGPL), aide pour brancher chrono et loggers, corrections prioritaires |

Logique : l'AGPL garde l'auto-hébergement gratuit, et ce qu'on paie, c'est le service hébergé (cloud, social, club) et l'accompagnement.

## Questions d'entretien et réponses préparées

Les questions qu'un recruteur ou un ingénieur de piste posera probablement, avec une réponse courte appuyée sur le code.

**Comment place-t-on un pilote sur la carte sans GPS ?**\
Le PDF Analysis donne l'heure de chaque passage aux 4 lignes de secteur. On interpole linéairement entre deux passages, donc vitesse constante dans un secteur. La position est exacte sur chaque ligne et fausse de quelques dizaines de mètres entre deux, et l'interface le dit (`replay.rs`).

**Comment connaît-on la position des lignes de secteur ?**\
On ne la connaît pas : Dorna ne la publie pas. On la déduit des temps de secteur du tour le plus rapide, en proportion. C'est biaisé par les lignes droites, et un tracé importé peut fournir ses propres lignes (colonne `splits` de la table `circuits`).

**Comment mesure-t-on l'usure des pneus sans télémétrie ?**\
Par la pente des moindres carrés des temps au tour sur les tours propres d'un relais. On retire le premier tour, les tours annulés, au stand, et ceux à plus de 2 % de la médiane. Le résultat est en ms perdues par tour.

**Comment trouve-t-on la ligne d'arrivée dans un fichier GPS anonyme ?** C'est l'endroit franchi le plus souvent dans le même sens. On teste environ 80 « portes » (un point + la direction de la trajectoire, 30 m de large), on compte les franchissements en avant par changement de signe du produit scalaire, et on garde la porte la plus franchie, à égalité la plus rapide.

**Pourquoi le delta ne se trompe-t-il pas dans une épingle ?** Parce qu'on ne cherche le point correspondant sur le meilleur tour qu'en avant de la dernière correspondance, dans une fenêtre d'un quart de tour. Sans ça, le point le plus proche pourrait être sur l'autre branche de l'épingle.

**Pourquoi Rust jusque dans le navigateur ?**\
Pour avoir un seul code d'analyse. Les parseurs amateurs et le chrono live tournent dans le navigateur, l'injecteur et l'API utilisent les mêmes types. Le crate `core` n'a aucune I/O, ce qui le rend compilable en WASM et testable sans infrastructure.

**Pourquoi pas de comptes ?**\
Une trace GPS est une donnée personnelle. En V1, elle reste sur l'appareil et le serveur n'a rien à protéger. Les comptes viendront avec le top 100, qui en a vraiment besoin.

**Pourquoi un relais serveur plutôt que du pair-à-pair pour le stand ?** Une page web ne peut pas être un serveur, et WebRTC sur la 4G a besoin d'un serveur de signalisation et d'un relais TURN : on a de toute façon un serveur. Le relais en mémoire est plus simple, rien n'est stocké, et la salle expire seule.

**Pourquoi SSE et WebSocket ?**\
SSE pour diffuser vers les navigateurs : sens unique, reconnexion automatique, HTTP simple. WebSocket pour l'ingestion à haut débit, par exemple du GPS à 10 Hz pour une grille entière.

**Comment sécurise-t-on l'écriture ?**\
Imports et ingestion live désactivés sans `IMPORT_TOKEN` d'au moins 16 caractères, jeton en `Bearer` comparé en temps constant. Salles du stand avec identifiant et clé de 128 bits, limites de taille, de débit et de nombre. Conteneur non root. Base en lecture seule possible.

**Qu'est-ce qui n'est pas encore prouvé ?**\
Réponse honnête : le parseur PDF n'a pas été vérifié sur de vrais PDF de plusieurs saisons, le live n'a pas tourné pendant une vraie session, les parseurs amateurs n'ont pas été vérifiés sur de vrais exports de chaque marque, et les lignes d'arrivée des tracés sont approximées. Tout est testé sur des données synthétiques.

**Que ferais-tu ensuite ?**\
Vérifier le parseur sur de vrais PDF, ajouter les circuits propres au MotoGP, brancher un logger Bluetooth quand un protocole est documenté, puis le top 100 par circuit avec vérification des traces.

### Démo en 5 minutes

1. `docker compose up -d --build`, ouvrir http://localhost:8000.
2. Analyse : montrer le tableau des relais et la chute de rythme, puis le replay avec les secteurs colorés.
3. Basculer en ISO et tourner la carte.
4. Dans un terminal : `motogp-ingest inject --session demo-rac --speed 10 --gps-every-ms 500` (avec le jeton) et montrer le Live qui bouge.
5. Ma journée circuit : déposer `examples/trackday-synthetic.gpx`, montrer la ligne trouvée, le tour idéal et le replay. Puis le chrono live en rejouant le fichier, et le QR code du partage au stand.
6. Passer la langue en anglais.
