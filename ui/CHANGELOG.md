# Changelog

What changed for people using the launcher. `src/lib/changelog.ts` reads this
file at build time and shows the section for the running version, once per
version, so every release needs a block here in **both** languages.

Group headings are fixed: `Neu` / `Besser` / `Behoben` / `Entfernt` for German,
`New` / `Better` / `Fixed` / `Removed` for English.

## 0.2.12 - 2026-12-07

### Behoben

- **Das Fenster lässt sich auf dem Mac wieder verschieben:** Die obere Leiste war als Ziehfläche markiert, aber Tauri verweigerte den Befehl, weil die Berechtigung `core:window:allow-start-dragging` fehlte. Unter Windows fiel das nicht auf, weil dessen WebView die Chromium-Ziehfläche ohnehin versteht. Jetzt zieht das Fenster auf dem Mac an der oberen Leiste; Doppelklick maximiert.
- **Keine Schlüsselbund-Dialoge mehr auf dem Mac:** macOS fragt bei jedem Zugriff auf den Schlüsselbund nach der Erlaubnis, solange der Launcher nicht signiert ist – der Dialog kam bei jedem Start wieder. Der Launcher fasst den Schlüsselbund dort nicht mehr an: Die Sitzung liegt in `session.json` im Launcher-Ordner und ist nur für den angemeldeten Benutzer lesbar (`0600`). Beim ersten Start nach dem Update ist eine neue Anmeldung nötig, danach bleibt das Konto dauerhaft gespeichert.
- **CurseForge-Downloads funktionieren wieder:** Der CDN verlangt seit Juli 2026 den API-Key auch beim Datei-Download. Der Launcher hängt ihn jetzt an Anfragen an `*.forgecdn.net` und baut den Download-Link aus der Datei-ID, wenn die API keinen liefert. Die falsche Meldung „Third-Party-Downloads verboten“ ist weg; lehnt die API einen Key ab, probiert der Launcher den nächsten.
- **Cover-Bilder bei „Instanz erstellen“ stapeln sich nicht mehr:** Die Vorschaukacheln waren absolut positioniert, ohne dass ein Container ihre Höhe vorgab. Sie stehen jetzt als 16:9-Kacheln in zwei Spalten.
- **Die Filter im Mod-Browser überlappen nicht mehr:** Kategorie-Liste und die Selects für Version und Einträge pro Seite hatten keine gemeinsame Höhenaufteilung; die Dropdowns lagen über dem Kategorie-Block. Auf niedrigen Fenstern scrollt die Kategorie-Liste jetzt für sich.

### Fixed

- **The launcher window can be moved on macOS again:** The top bar was marked as a drag region, but Tauri rejected the command because the `core:window:allow-start-dragging` capability was missing. It only worked on Windows because that WebView understands Chromium's drag region anyway. The window now moves by the top bar on macOS; a double click maximizes it.
- **No more macOS Keychain dialogs:** macOS asks for permission on every Keychain access while the launcher is unsigned, and the dialog returned on every start. The launcher no longer touches the Keychain there: the session lives in `session.json` in the launcher folder and is readable only by the signed-in user (`0600`). One new sign-in is needed after this update; after that the account stays saved.
- **CurseForge downloads work again:** since July 2026 the CDN also requires the API key for file downloads. The launcher now sends it with requests to `*.forgecdn.net` and builds the download link from the file ID when the API returns none. The bogus “third-party downloads are blocked” message is gone; when the API rejects a key, the launcher tries the next one.
- **Cover images in “Create instance” no longer stack:** The preview tiles were absolutely positioned without a container giving them height. They are now 16:9 tiles in two columns.
- **The mod-browser filters no longer overlap:** The category list and the version/page-size selects had no shared height split; the dropdowns covered the category block. In short windows the category list now scrolls on its own.

## 0.2.11 - 2026-12-03

### Behoben

- **Sidebar und Desktop-Layout sind zurück:** Tailwind schreibt seine Haltepunkte in der neuen Medien-Syntax (`width >= …`), die ältere WebKit-Versionen unter macOS komplett verwerfen. Damit fiel jede Größenanpassung aus: keine Seitenleiste, Handy-Layout im Vollbild, einspaltige Einstellungen. Der Build schreibt sie jetzt als `min-width`/`max-width`, was jeder WebView versteht.
- **Kein Ruckeln mehr:** Jede Mausbewegung schrieb ein neues `transform` auf das bildschirmgroße, gefilterte Hintergrundbild und ließ es 350 ms nachziehen; dazu kamen 40 Schatten-Füllungen pro Frame für die Partikel. Der Versatz läuft jetzt einmal pro Frame, die Partikel werden als fertige Sprites gezeichnet.
- **Microsoft-Anmeldung klappt beim ersten Versuch:** Der lokale Anmelde-Server lauschte nur auf IPv4, während Browser `localhost` zuerst über IPv6 (`::1`) auflösen. Er lauscht jetzt auf beiden und antwortet, egal welchen Weg der Browser nimmt.
- **Instanz erstellen steht nicht mehr leer da:** Die Versionsliste kommt jetzt aus dem Kern, der das Mojang-Manifest ohnehin mit Sechs-Stunden-Cache und zwei Servern vorhält – also auch offline und hinter einem Proxy. Schlägt es fehl, fragt die Oberfläche selbst nach und nennt den Grund samt „Erneut laden“, statt nur leer dazustehen.
- **Der Update-Knopf verschwindet nicht mehr:** Während der Prüfung blieb nur ein blasser, kaum lesbarer Knopf übrig. Jetzt dreht sich ein Spinner, der Knopf bleibt lesbar, und ein Fehlschlag nennt den Grund aus dem Kern statt nur „fehlgeschlagen“.
- **Minecraft startet auf dem Mac jetzt auch ohne eigenes Java:** Die von Mojang geladene Runtime liegt unter `jre.bundle/Contents/Home`, nicht unter `bin/java`; der Launcher fand sie nicht und setzte außerdem kein Ausführungsrecht. Beides ist behoben, und Java 8/16 auf Apple Silicon nutzt wie beim offiziellen Launcher die x64-Runtime (über Rosetta 2).
- **Java-Suche und Verknüpfung auf dem Mac:** Der Launcher findet installiertes Java jetzt auch in `~/Library/Java/JavaVirtualMachines`, in Mojangs eigener Runtime und in Homebrew – wichtig, weil aus dem Finder gestartete Apps den Shell-`PATH` nicht erben. Die Windows-Verknüpfung erscheint im Kontextmenü nicht mehr auf macOS.

### Fixed

- **Sidebar and desktop layout are back:** Tailwind writes its breakpoints in the newer media syntax (`width >= …`), which older WebKit builds on macOS drop altogether. Every size adaptation was gone: no sidebar, phone layout in fullscreen, single-column settings. The build now emits `min-width`/`max-width`, which every WebView understands.
- **No more stutter:** every mouse move wrote a new `transform` onto the full-screen, filtered background image and let it trail for 350 ms; on top of that came 40 shadowed fills per frame for the particles. The offset now runs once per frame and the particles are drawn from finished sprites.
- **Microsoft sign-in works on the first try:** the local sign-in server only listened on IPv4 while browsers resolve `localhost` to IPv6 (`::1`) first. It now listens on both and answers whichever way the browser goes.
- **Creating an instance no longer stands empty:** the version list now comes from the core, which keeps the Mojang manifest with a six-hour cache and two hosts anyway — so it arrives offline and behind a proxy too. If that fails, the UI asks on its own and names the reason plus a “Try again” instead of just standing there empty.
- **The update button no longer disappears:** while checking, only a faded, barely readable button was left. It now shows a spinner, stays readable, and a failure names the reason from the core instead of just “failed”.
- **Minecraft now starts on a Mac without its own Java:** Mojang's runtime lives in `jre.bundle/Contents/Home`, not `bin/java`; the launcher never found it and also left the files without execute permission. Both are fixed, and Java 8/16 on Apple Silicon uses the x64 runtime like the official launcher (via Rosetta 2).
- **Java discovery and shortcuts on a Mac:** the launcher now also finds Java in `~/Library/Java/JavaVirtualMachines`, Mojang's own runtime and Homebrew — which matters because Finder-launched apps do not inherit the shell `PATH`. The Windows shortcut entry no longer appears in the macOS context menu.

## 0.2.10 - 2026-11-29

### Neu

- **Fehlende Minecraft-Versionen installieren sich selbst:** Vor dem Start prüft der Launcher, ob die Basisversion samt `<version>.json`, `<version>.jar`, Libraries und Natives vollständig ist. Fehlt etwas, lädt er es automatisch von Mojang nach – im normalen Startbalken sichtbar. Das gilt auch, wenn dabei erst ein Fabric-, Quilt-, Forge- oder NeoForge-Profil aufgelöst oder installiert wird.
- **Server-Adressen mit SRV-Record:** Der Server-Ping liest jetzt den `_minecraft._tcp`-Eintrag, so wie es Minecraft selbst tut. Große Netzwerke wie Hypixel oder 2b2t haben keinen A-Record auf Port 25565 und sahen bisher offline aus. Die Abfrage läuft über DNS-over-HTTPS; schlägt sie fehl, wird direkt verbunden.
- **Fortschritt beim Reparieren:** Der Reparatur-Balken zeigt jede geprüfte und nachgeladene Datei (Versions-JSON, JARs, Assets, Java), statt bis zum Ende bei 2 % zu stehen.

### Besser

- **Reparieren prüft die ganze Installation:** Versions-JSON, Client-JAR, jede Library von Basis und Modloader gegen Größe und SHA-1, alle Asset-Objekte über ihren Hash und die Java-Runtime. Die Natives werden frisch aus den geprüften Archiven entpackt.
- **Fit für langsame oder abbrechende Verbindungen:** Jeder Download schreibt zuerst in eine eigene `.tmp`-Datei, prüft Größe und SHA-1 und ersetzt die Zieldatei erst dann. Auch zwei gleichzeitig startende Instanzen derselben Version können sich nicht mehr gegenseitig eine halbe JAR unterschieben.
- **Prüfsummen auch ohne Manifest-Angabe:** Nennen Fabric- oder Quilt-Profile für eine Library keinen SHA-1, holt der Launcher ihn aus dem Maven-Sidecar und prüft damit den Download.

### Behoben

- **„Die Basisversion ist nicht installiert“ ist weg:** Statt den Start abzubrechen, installiert der Launcher die Version nach – oder erzeugt ein fehlendes bzw. unlesbares Loader-Profil aus der Profil-ID neu. `bamboo-launcher repair <loader-id>` kann das ebenfalls.
- **Beschädigte JARs werden ersetzt:** Fehlende, 0-Byte-, zu große oder im SHA-1 abweichende Dateien (etwa `lwjgl-freetype`) werden gelöscht und sauber neu geladen; ein halb geschriebenes Versions-JSON wird neu aufgebaut.
- **Reparieren bei laufendem Spiel:** Die Reparatur bricht jetzt mit einer klaren Meldung ab, statt an gesperrten DLLs und JARs hängenzubleiben.
- **Start bricht nicht mehr an einer kaputten Client-JAR ab:** Client-JAR und Natives werden vor jedem Start über ihren SHA-1 geprüft; fehlt der Asset-Index, wird er nachgeladen.

### New

- **Missing Minecraft versions install themselves:** before a launch, the launcher checks that the base version is complete (`<version>.json`, `<version>.jar`, libraries and natives). If anything is missing, it downloads it from Mojang automatically, with progress in the normal launch bar. The same applies when a Fabric, Quilt, Forge or NeoForge profile has to be resolved or installed first.
- **Server addresses with SRV records:** the server ping now reads the `_minecraft._tcp` record, just like Minecraft itself. Large networks such as Hypixel or 2b2t have no A record on port 25565 and used to look offline. The lookup uses DNS-over-HTTPS; if it fails, the launcher connects directly.
- **Repair progress:** the repair bar now shows every file it checks and re-downloads (version JSON, JARs, assets, Java) instead of sitting at 2 % until the end.

### Better

- **Repair checks the whole installation:** version JSON, client JAR, every library of the base and the mod loader against size and SHA-1, all asset objects by hash, and the Java runtime. Natives are extracted fresh from the verified archives.
- **Ready for slow or interrupted connections:** every download writes to its own `.tmp` file first, verifies size and SHA-1, and only then replaces the destination. Two instances of the same version starting at once can no longer hand each other a half-written JAR.
- **Checksums even without a manifest entry:** when Fabric or Quilt profiles list no SHA-1 for a library, the launcher fetches it from the Maven sidecar and verifies the download.

### Fixed

- **“The base version is not installed” is gone:** instead of stopping the launch, the launcher installs the version – or rebuilds a missing or unreadable loader profile from its profile ID. `bamboo-launcher repair <loader-id>` can do the same.
- **Damaged JARs are replaced:** missing, zero-byte, wrong-size or hash-mismatched files (such as `lwjgl-freetype`) are deleted and downloaded again; a half-written version JSON is rebuilt.
- **Repairing while the game runs:** repair now stops with a clear message instead of getting stuck on locked DLLs and JARs.
- **Launches no longer fail on a broken client JAR:** client JAR and natives are verified against their SHA-1 before every start; a missing asset index is downloaded again.

## 0.2.9 - 2026-11-22

### Neu

- **Vorschaubilder für alle Cosmetics:** Bamboo Sticks, Furry Ears, Furry Tail und Strohhut zeigen im Shop und in der Bibliothek ein eigenes Bild statt eines Platzhalters. Die Bilder liegen im Launcher und brauchen keinen Katalog vom Server.
- **Instanz-Doktor:** In den Instanz-Einstellungen steht jetzt ein Bericht: fehlende Basisversion, Mods ohne Loader, fehlende Fabric API, doppelte Mods, Cosmetics-Mod nicht vorhanden und Resourcepacks, die im Ordner liegen, aber nicht ausgewählt sind. Wo der Launcher helfen kann, steht ein Knopf daneben.
- **Cosmetics-Status pro Instanz:** Die Cosmetics-Ansicht zeigt für jede Instanz, ob die Mod aktiv ist, noch eingesetzt wird, wegen fehlender Fabric API nicht läuft oder weil die Instanz ausgeschlossen bzw. keine 26.3-Fabric-Instanz ist.

### Behoben

- **Resourcepacks kommen im Spiel an:** Ein heruntergeladenes oder selbst hochgeladenes Paket landet in `resourcepacks/`, wurde aber nie in der `options.txt` ausgewählt – deshalb war es im Spiel nicht zu sehen. Der Launcher trägt es jetzt beim Installieren und beim nächsten Start ein, auch wenn das Paket für eine andere Pack-Version gebaut wurde.
- **Vorhandene Pakete werden einmalig übernommen:** Instanzen, die schon Pakete im Ordner hatten, bekommen sie beim nächsten Start einmalig ausgewählt. Danach gilt die Auswahl im Spiel: Was dort abgewählt wird, bleibt abgewählt.
- **Slim-Skins werden richtig gerendert:** Die Skin-Variante kam bisher nur aus einer lokalen Datei; was Mojang zum aktiven Skin meldet, wurde ignoriert. Ein Slim-Skin lief deshalb als Classic-Modell, und Arme und Hände saßen falsch. Jetzt zählt Mojangs Angabe, und der Ärmel-Overlay liegt gleichmäßig auf beiden Seiten auf.
- **Cosmetics sind sofort da:** Die Cosmetics-Mod wird jetzt mit dem Launcher ausgeliefert und automatisch in jede 26.3-Fabric-Instanz gelegt, die nicht ausgeschlossen ist. Vorher lagen nur die Pakete im Ordner, im Spiel hat sie niemand geladen. Eine selbst installierte Cosmiq-Fassung gewinnt und bleibt unangetastet.
- **Cosmetics-Mod braucht Fabric API:** Die Mod hängt von Fabric API ab. Der Launcher setzt sie deshalb nur noch in Instanzen ein, in denen Fabric API liegt – sonst hätte Fabric die Mod beim Start mit einem Ladefehler quittiert.

### Entfernt

- **Bamboo Client ist wieder raus:** Der Schalter in der Sidebar, die Client-Module und die mitgelieferten Client-Jars sind entfernt. Der Launcher konzentriert sich wieder auf Instanzen, Mods und Bamboo Cosmetics.

### New

- **Preview pictures for every cosmetic:** Bamboo Sticks, Furry Ears, Furry Tail and Strohhut show their own artwork in the shop and library instead of a placeholder. The images ship with the launcher and do not need a catalog from the server.
- **Instance doctor:** The instance settings now include a report: missing base version, mods without a loader, missing Fabric API, duplicate mods, cosmetics mod not installed, and resource packs that sit in the folder without being selected. Where the launcher can help, a button sits next to the finding.
- **Cosmetics status per instance:** The cosmetics view shows for every instance whether the mod is active, will be installed on the next start, is blocked by a missing Fabric API, or the instance is excluded or not a 26.3 Fabric instance.

### Fixed

- **Resource packs reach the game:** a downloaded or uploaded pack lands in `resourcepacks/` but was never selected in `options.txt`, so the game never showed it. The launcher now selects it on install and on the next start, including packs built for another pack format.
- **Existing packs are adopted once:** instances that already had packs in the folder get them selected once on the next start. After that the in-game choice wins: a pack you switch off there stays off.
- **Slim skins render correctly:** the skin variant only came from a local file; what Mojang reports for the active skin was ignored. A slim skin therefore ran as a classic model, with arms and hands in the wrong place. Mojang's value wins now, and the sleeve overlay sits evenly on both sides.
- **Cosmetics are there right away:** the cosmetics mod now ships with the launcher and is placed into every 26.3 Fabric instance that is not excluded. Before, only the packages were in the folder and nothing loaded them in game. A Cosmiq build you installed yourself wins and is never touched.
- **Cosmetics mod needs Fabric API:** the mod depends on Fabric API, so the launcher only places it into instances that have Fabric API installed – otherwise Fabric would fail to load it at startup.

### Removed

- **The Bamboo Client is gone again:** the sidebar switch, the client modules and the bundled client jars are removed. The launcher is back to instances, mods and Bamboo Cosmetics.

## 0.2.8 - 2026-11-22

### Behoben

- **CurseForge funktioniert ohne eigenen Key:** Jeder Build bringt den Key des Launchers mit. Suche, Projektseiten, Modpack-Importe und Inhalts-Updates nutzen ihn für alle Nutzer; niemand trägt mehr einen eigenen Key ein.
- **Ein alter Key kann die Mod-Suche nicht mehr blockieren:** Keys aus früheren Fassungen und Einstellungsdateien werden ignoriert. Bisher konnte ein dort abgelaufener Key den gültigen Build-Key verdrängen, sodass CurseForge „Key ungültig“ meldete.
- **Ressourcenpakete aus Modpacks werden installiert:** Ein `.zip` im CurseForge-Manifest ist ein Ressourcen- oder Shaderpaket und landet jetzt in `resourcepacks/` bzw. `shaderpacks/`. Vorher wurde es als „keine .jar“ abgelehnt und der ganze Import brach ab.
- **Eine kaputte Datei stoppt den Import nicht mehr:** Was sich nicht installieren lässt, wird übersprungen. Der Rest kommt an, und am Ende nennt der Launcher die übersprungenen Dateien samt Grund.
- **Importierte Instanzen stimmen jetzt:** Der Export schreibt Name, Minecraft-Version, Loader, Bild, Beschreibung und RAM unter `instance`; der Import las nur die oberste Ebene und machte aus jedem Pack „Profil“ mit Minecraft 1.21. Jetzt kommen alle Angaben an, und der Loader aus dem Manifest wird direkt mitinstalliert.
- **Versionswechsel kennt die Store-Metadaten wieder:** Bei importierten Instanzen fehlten Projekt-ID und Quelle, deshalb fand der Wechsel keine Store-Version und hätte die Dateien sogar entfernt. Der Launcher identifiziert sie jetzt über SHA-1/Fingerprint und schreibt sie in die Bestandsdatei; was sich nicht zuordnen lässt, bleibt stehen und wird als ungeprüft gemeldet.
- **Ein Start ohne Ergebnis sagt jetzt, warum:** Schlägt der Start fehl, erscheint eine Fehlermeldung statt eines kurz aufblitzenden Ladebalkens. Beendet sich Minecraft unerwartet, nennt ein Hinweis den Exit-Code und verweist auf die Crash-Analyse.
- **CurseForge-Mods passen jetzt zum Loader der Instanz:** Die API nennt den Loader einer Datei nur in ihrer Versionsliste. Bisher galt deshalb jede Datei als loaderlos, und aus einer CurseForge-Suche landete die neueste Datei in der Instanz – auch eine NeoForge-Datei in einer Fabric-Instanz. Jetzt werden nur Dateien für den eigenen Loader angeboten und eingebaut.
- **Mod-Version wechseln funktioniert wieder:** Beim Wechsel einer CurseForge-Mod auf eine andere Version fehlten Projekt-ID und Quelle in der Anfrage, deshalb brach der Wechsel mit „CurseForge-Projekt-ID fehlt“ ab. Die Angaben werden jetzt mitgeschickt, und der Wechsel bleibt auch nach einem Neustart korrekt zugeordnet.
- **Minecraft installiert sich beim Anlegen der Instanz selbst:** Fehlt die Basisversion (z. B. `26.3`), lädt der Launcher sie samt Java, Libraries und Assets herunter, bevor die Instanz fertig ist. Bisher endete das Anlegen mit „Basisversion nicht installiert“. Dasselbe gilt beim Versionswechsel und beim Start einer Instanz.

### Entfernt

- Das Key-Feld unter Einstellungen → Erweitert. Die Karte zeigt nur noch, dass der Key enthalten ist.

### Fixed

- **CurseForge works without your own key:** every build ships the launcher's key. Search, project pages, modpack imports and content updates use it for all users; nobody has to enter a key any more.
- **An old key can no longer block mod search:** keys from earlier versions and settings files are ignored. Previously an expired key there could override the valid build key, so CurseForge reported an invalid key.
- **Resource packs from modpacks install:** a `.zip` in a CurseForge manifest is a resource or shader pack and now goes into `resourcepacks/` or `shaderpacks/`. It used to be rejected as “not a .jar”, which aborted the whole import.
- **One broken file no longer stops the import:** anything that cannot be installed is skipped. The rest arrives, and the launcher names the skipped files and reasons at the end.
- **Imported instances are correct now:** the export writes name, Minecraft version, loader, cover, description and RAM under `instance`; the import only read the top level, turning every pack into “Profil” with Minecraft 1.21. All values arrive now, and the loader named in the manifest is installed during the import.
- **The version switch finds store metadata again:** imported instances had no project id or source, so the switch found no store version and would even have removed the files. The launcher now identifies them by SHA-1/fingerprint and records them in the ledger; anything it cannot match stays in place and is listed as unverified.
- **A launch without a result now says why:** a failed launch shows an error instead of a loading bar that vanishes. If Minecraft exits unexpectedly, a notice names the exit code and points to the crash analysis.
- **CurseForge mods now match the instance's loader:** the API only names a file's loader inside its version list. Every file therefore counted as loader-agnostic, and a CurseForge search could put the newest file into the instance – including a NeoForge build in a Fabric instance. Only files for the instance's own loader are offered and installed now.
- **Changing a mod's version works again:** switching a CurseForge mod to another version left out the project id and source, so it failed with “CurseForge project id missing”. Both are sent now, and the item stays attached to its project after a restart.
- **Minecraft installs itself when you create an instance:** if the base version (e.g. `26.3`) is missing, the launcher downloads it together with Java, libraries and assets before finishing the instance. Creating one used to end with “base version not installed”. The same now applies to changing an instance's version and to starting it.

### Removed

- The key field under Settings → Advanced. The card now only states that the key is built in.

## 0.2.7 - 2026-11-11

### Neu

- **Neue Startseite „Weiterspielen“:** Die letzte Welt steht als große Karte oben, darunter folgen Welten, Server und Profile. Ein Klick startet, der Laufzustand ist direkt sichtbar. Die Startseite liegt auf dem Theme-Hintergrund.
- **Quick Play für Welten:** Ab Minecraft 1.20 öffnet „Weiter spielen“ die Welt direkt, ohne Umweg über das Hauptmenü. Ältere Versionen starten weiterhin das Profil.
- **Welten und Server anpinnen:** Favoriten stehen oben und bleiben lokal gespeichert. Server merken sich außerdem den letzten Beitritt.
- **Server direkt von der Startseite:** Ping, Spielerzahl und das passende Profil stehen neben dem Server. „Beitreten“ startet die Instanz und verbindet; das Plus öffnet direkt den Server-Dialog.
- **Hintergrund und Effekte auch bei Preset-Themes:** Bild, Partikel und Glow lassen sich in Darstellung jetzt unabhängig abschalten, ohne auf eigene Farben zu wechseln.
- **CurseForge-Key beim Umstieg:** Der Key aus der alten Electron-Fassung wird übernommen. Fehlt er in der Mod-Suche, führt „Key hinterlegen“ direkt zu Einstellungen → Erweitert.

### Besser

- Die Startseite zeigt relative Spielzeit, Version, Loader und den letzten Serverstatus statt einer Sammlung von Links.
- Startende Instanzen zeigen „Startet“ mit Spinner; erst wenn das Spiel läuft, wechselt der Knopf auf „Beenden“.
- Profil- und Serverlisten sortieren angepinnte Einträge nach oben und lassen sich ohne Umweg über die jeweilige Ansicht starten.
- Die Bamboo-Marker vor Überschriften sind entfernt; die Startseite arbeitet mit Typografie, Abständen und einer Akzentfarbe statt mit Dekoration.

### Behoben

- Ohne Hintergrundbild zeigte der Start einen falschen Basiston statt der Theme-Fläche.
- Helligkeit und Unschärfe wurden bei Preset-Themes ignoriert; beide Regler wirken jetzt auch dort.
- Ein Weltname für Quick Play wird vor dem Start geprüft: nur ein direkter Ordnername aus `saves/` erreicht das Spiel.

### New

- **New “Continue playing” home:** The last world is the large hero, followed by worlds, servers and profiles. One click starts it, and the running state is visible right there. The page sits on the theme background.
- **Quick Play for worlds:** From Minecraft 1.20, “Continue” opens the world directly instead of stopping at the main menu. Older versions still start the profile.
- **Pin worlds and servers:** Favourites stay on top and are saved locally. Servers also remember the last join.
- **Servers on the home page:** Ping, player count and the matching profile sit next to each server. “Join” starts the instance and connects; the plus opens the server dialog directly.
- **Background and effects for preset themes:** Image, particles and glow can now be switched off independently under Appearance without changing to custom colours.
- **CurseForge key survives the switch:** The key from the old Electron build is picked up. When it is missing in mod search, “Add key” opens Settings → Advanced directly.

### Better

- The home page shows relative play time, version, loader and last server status instead of a collection of links.
- Starting instances show “Starting” with a spinner; only a running game switches the button to “Stop”.
- Profile and server lists sort pinned entries to the top and can start them without opening the full view.
- The bamboo markers before headings are gone; the home page relies on type, spacing and one accent colour instead of decoration.

### Fixed

- Without a background image the home page showed the wrong base tone instead of the theme surface.
- Brightness and blur were ignored for preset themes; both sliders now apply there too.
- A Quick Play world name is checked before launch: only a direct folder name from `saves/` reaches the game.

## 0.2.6 - 2026-11-11

### Neu

- **Umstieg von Electron:** Wer noch eine 0.2.4 oder älter installiert hat, bekommt beim nächsten Update-Check die 0.2.6 angeboten. Der Electron-Build kann sich nicht selbst ersetzen: Er lädt das Rust-Paket herunter und startet den Installer beim Neustart. Wer lieber von Hand installiert, findet die Pakete für Windows, macOS (Apple Silicon und Intel) und Linux auf der Website und am Release.
- Die Kopfzeile zeigt Konto und Skin sofort aus dem lokalen Zwischenspeicher und tauscht die Daten im Hintergrund gegen den echten Stand; der leere „Kein Konto“-Zustand beim Start ist weg.

### Besser

- Vor jedem Start wird die Microsoft-Anmeldung still aufgefrischt, wenn ihr Token in den nächsten zehn Minuten abläuft. Der Start wartet höchstens acht Sekunden darauf, danach läuft er mit dem alten Token weiter.
- Sprache und Standard-Optionen schreibt der Launcher nur beim allerersten Start einer Instanz. Danach gehören die Werte dem Spiel: Änderungen im Spiel werden nicht mehr bei jedem Start überschrieben.
- Der Start der Instanz beginnt erst, wenn die Oberfläche fertig gerendert hat; der Launcher schiebt sich nicht mehr vor das Spiel und der Fortschritt ist von der ersten Sekunde an sichtbar.
- Der Screenshot-Tab zeigt beim Laden sechs Platzhalter-Kacheln statt eines leeren Rasters.
- Das Fenster für den Versionswechsel ist breiter, und Fabric-, Forge- und NeoForge-Versionen stehen nummerisch sortiert mit der neuesten oben.
- Ein fehlgeschlagenes Modpack-Update lässt das Fenster offen und zeigt den Fehler, statt „fertig“ zu melden und den Rest zu verschlucken.

### Behoben

- Beim Instanzstart blitzten zahlreiche Konsolenfenster auf. Java, `reg`, `taskkill` und PowerShell laufen jetzt ohne eigenes Fenster.
- Die Update-Prüfung meldete Updates, die es nicht gab. Sie vergleicht jetzt die Versions-ID der Datei statt nur ihren Namen.
- Mods ließen sich oft nicht löschen, weil Windows die Datei noch gesperrt hielt oder der Name mit `.disabled` nicht passte. Der Launcher probiert beide Namen, entfernt Schreibschutz und wiederholt den Versuch.
- Die Mausempfindlichkeit wurde verdoppelt: Der Launcher rechnete mit 100 %, Minecraft nutzt 200 %. 60 % im Launcher sind jetzt 60 % im Spiel.
- Der Tab „Übersicht“ in den Instanz-Einstellungen war leer und ist entfernt; die Einstellungen starten auf „Spiel“.

### Entfernt

- Der leere Tab „Übersicht“ in den Instanz-Einstellungen.
- Der Knopf „Alle aktualisieren“ über der Instanzenliste. Modpacks werden dort aktualisiert, wo sie hingehören: in der Instanz.

### New

- **Coming from Electron:** anyone still on 0.2.4 or older is offered 0.2.6 on the next update check. The Electron build cannot replace itself: it downloads the Rust package and runs the installer on restart. If you would rather install by hand, the packages for Windows, macOS (Apple Silicon and Intel) and Linux are on the website and on the release page.
- The header shows account and skin immediately from the local cache and swaps in the real state in the background, so the empty "no account" flash at startup is gone.

### Better

- Before every launch the Microsoft session is refreshed silently when its token expires within ten minutes. The launch waits at most eight seconds for it, then continues with the old token.
- Language and default options are written only on an instance's very first launch. After that the values belong to the game, so in-game changes are no longer overwritten on every start.
- An instance launch starts only after the interface has rendered; the launcher no longer pushes itself in front of the game, and the progress bar is visible from the first second.
- The screenshots tab shows six placeholder tiles while loading instead of an empty grid.
- The version switch window is wider, and Fabric, Forge and NeoForge versions are sorted numerically with the newest on top.
- A failed modpack update keeps the window open and shows the error instead of reporting "done" and swallowing the rest.

### Fixed

- Console windows flashed up during instance launches. Java, `reg`, `taskkill` and PowerShell now run without a window of their own.
- The update check reported updates that did not exist. It now compares the file's version ID instead of only its name.
- Mods often could not be deleted because Windows still held the file or the name did not match with `.disabled`. The launcher tries both names, clears the read-only flag and retries.
- Mouse sensitivity was doubled: the launcher assumed 100 %, Minecraft uses 200 %. 60 % in the launcher is now 60 % in the game.

### Removed

- The empty "Overview" tab in the instance settings.
- The "Update all" button above the instance list. Modpacks are updated where they belong: in the instance.

## 0.2.5 - 2026-11-10

### Neu

- Der große Schnitt: Der Launcher läuft komplett auf Rust und Tauri. Die Electron-Shell ist entfernt, es gibt keinen Node- oder Chromium-Unterbau mehr; Start, Anmeldung, Instanzen, Mods, Modpacks, Downloads, Cosmetics und Einstellungen laufen im Rust-Kern, die Oberfläche spricht über Tauri-Commands mit ihm.
- Für Windows, macOS und Linux gibt es wieder Installationspakete: MSI und NSIS unter Windows, DMG unter macOS, DEB, RPM und AppImage unter Linux, jeweils mit eigenem Icon.
- CurseForge lässt sich im Rust-Build vollständig nutzen: suchen, Projektseite lesen, Version wählen und installieren; ein in der Oberfläche hinterlegter API-Key wird übernommen.
- Modpack-Installation fragt vor dem Download nach der Minecraft-Version, wenn das Pack mehrere anbietet; bei nur einer Version wird automatisch die neueste passende genommen.
- Der Kosmetik-Shop bringt seinen Katalog mit und bleibt auch dann gefüllt, wenn GitHub nicht erreichbar ist.
- Cosmetics-Pakete kommen jetzt in jeder Instanz an: Beim Installieren legt der Launcher sie in `bamboo/cosmetics` der Instanz ab, beim Löschen nimmt er sie dort wieder zurück.
- In *Anpassen → Cosmetics* lässt sich unter „Automatisch in Instanzen“ pro Instanz abschalten, dass sie die Pakete bekommt. Ausgeschlossene Instanzen bekommen nichts Neues und verlieren ihre Kopien; selbst gebaute Pakete bleiben liegen.
- Die Spieloptionen erreichen jetzt wirklich das Spiel: Sichtweite, Sichtfeld, GUI-Skalierung, Lautstärken, Chat, Barrierefreiheit und die Tastaturbelegung schreibt der Launcher bei jedem Start in die `options.txt` der Instanz.
- Profile lassen sich wieder exportieren und importieren: als Bamboo-`.zip` oder als `.mrpack`, mit Vorschau vor dem Import und wählbaren Inhaltsarten.
- Fertige Instanzen aus Prism/MultiMC, der CurseForge App und der Modrinth App lassen sich übernehmen: Der Launcher erkennt Quelle, Minecraft-Version und Loader am Ordner, kopiert nur die gewählten Inhalte und installiert den Loader selbst. Auf Wunsch landet das Paket in einer bestehenden Instanz; vorhandene Dateien und Welten werden dabei nicht überschrieben.
- CurseForge-Modpacks (ZIP mit `manifest.json`) lassen sich importieren: Der Launcher erkennt den Loader aus dem Manifest, lädt jede Mod über ihre Projekt- und Datei-ID und trägt sie als CurseForge-Inhalt in die Bestandsdatei ein.
- Quilt ist ein vollwertiger Loader: Der Launcher installiert ihn aus Quilt Meta, legt das Startprofil an, aktualisiert ihn und importiert Modpacks, die Quilt verlangen.
- Importierte Packs lassen sich aktualisieren: In den Instanz-Einstellungen unter *Erweitert → Wartung* wählst du die neue Pack-Datei. Der Launcher gleicht Projekt- und Datei-IDs ab, lädt nur geänderte Mods, entfernt, was das Pack nicht mehr führt, und lässt eigene Mods stehen.
- Klonen, Reparieren und Desktop-Verknüpfung funktionieren wieder; die Verknüpfung startet die Instanz direkt.
- Neue Ansichten mit echten Daten: Welten einer Instanz, Screenshots zum Löschen und Öffnen, Statistik aus den Spielständen und ein Server-Ping im Mehrspieler-Tab.
- Der Skin-Editor speichert lokal und lädt zu Mojang hoch; Capes lassen sich aus dem eigenen Profil wählen.
- Die Crash-Analyse erkennt Speichermangel, altes Java, fehlende Abhängigkeiten, doppelte Mods, Mixin-Fehler und beschädigte JARs und bietet passende Reparaturen an, inklusive Zurücknehmen.
- Vor jedem Start prüft der Launcher die Mods der Instanz: doppelte Mods, fehlende Abhängigkeiten sowie Mods für einen anderen Loader oder eine andere Minecraft-Version erscheinen in einem Dialog. Einzelne Dateien lassen sich direkt deaktivieren, und starten geht weiterhin bewusst.
- Updates laufen jetzt im Launcher: „Nach Updates suchen“ holt die neue Version im Hintergrund und prüft ihre Signatur, „Neu starten“ spielt sie ein und startet den Launcher neu. Ein Installationspaket muss dafür nicht mehr heruntergeladen werden.
- Vor jedem Modpack-Update, jedem Versionswechsel und jedem Import sichert der Launcher Welt und Konfiguration der Instanz; die letzten Sicherungen bleiben liegen, ältere werden automatisch entfernt.
- Unter *Instanz-Einstellungen → Erweitert → Sicherungen* siehst du die angelegten Sicherungen, kannst eine von Hand erstellen, eine einspielen oder löschen. Beim Einspielen bleiben Dateien erhalten, die die Sicherung nicht kennt.
- Ohne Microsoft-Konto und ohne eigene Skin zeigt die Cosmetics-Vorschau eine mitgelieferte Standardskin, damit Pakete auch vor der Anmeldung beurteilbar sind.

### Besser

- Mehrere Microsoft-Konten: weitere Konten verbinden, zwischen ihnen wechseln und einzelne wieder entfernen; eine laufende Anmeldung lässt sich abbrechen.
- Modpack-Installation lädt fehlende Dateien in einem zweiten Durchlauf nach, statt das ganze Pack zu verwerfen.
- Der Import prüft nach dem Entpacken jede Override-Datei und schreibt fehlende nach; FancyMenu-, Drippy- und ähnliche Konfigurationen bleiben dadurch nicht mehr sporadisch aus.
- Mods, Ressourcenpakete, Shader und Welten aus den Overrides stehen nach dem Import in der Inhaltsliste der Instanz.
- Die Fußleiste räumt fertige Installationen, Importe und Reparaturen nach ein paar Sekunden von selbst weg; Fehler bleiben stehen, bis du sie schließt.
- Die Seite, die der Browser nach der Anmeldung zeigt, trägt jetzt das Bamboo-Gesicht: Logo, kurze Meldung und ein Akzent statt der generischen Erfolgskarte.
- Mehrere Instanzen gleichzeitig: Der Start überschreibt die Natives einer bereits laufenden Minecraft-Version nicht mehr, und eine schon laufende Instanz lässt sich nicht versehentlich doppelt starten.
- Die eingestellte Spielsprache kommt jetzt wirklich im Spiel an: Der Launcher schreibt sie bei jedem Start in die `options.txt` der Instanz, auch bei Modpacks mit YOSBR.
- Der Launcher merkt sich Fenstergröße, Position und Maximiert-Zustand; nach einem Neustart öffnet er wieder genau so.
- Mehrere laufende Instanzen teilen sich unten einen Platz: Sie wechseln sich alle paar Sekunden mit einer kurzen Bewegung ab, kleine Punkte zeigen, wie viele laufen, und beim Darüberfahren hält der Wechsel an.
- Der Vollbildstart greift jetzt zuverlässig: Der Launcher schreibt den Schalter bei jedem Start in die `options.txt`, statt sich auf den Wert zu verlassen, den das Spiel zuletzt gespeichert hat.
- „Inhalte hinzufügen“ in einem Inhalts-Tab einer Instanz öffnet den Browser wieder in genau diesem Bereich, auch wenn dort vorher schon gestöbert wurde; die Auswahl bleibt nicht mehr beim zuletzt besuchten Inhaltstyp hängen. Auch ein zweiter Klick auf denselben Bereich baut den Browser neu auf, statt auf dem alten Tab stehen zu bleiben.
- Die Update-Prüfung fragt in zwei Sammelanfragen nach dem Stand aller Dateien einer Instanz, statt für jede Mod eine eigene Versionsliste zu holen.
- Die Fenstergröße wird schon während des Spielens gemerkt, nicht erst beim sauberen Schließen; ein abgebrochener Dev-Start verliert sie nicht mehr. Minimiert speichert der Launcher keine 0×0-Größe.
- Alte Instanzen im `profiles`-Ordner des Spielverzeichnisses erscheinen jetzt auch dann in der Liste, wenn die Wurzeldatei der Vorgänger-App fehlt oder auf einen anderen Ordner zeigt.
- Die Prüfung vor dem Start meldet keine falschen Lücken mehr: Bibliotheken, die der Loader selbst mitbringt, und Bibliotheken, die eine Mod als Jar-in-Jar mitliefert, gelten jetzt als vorhanden.

### Behoben

- „Reparieren“ meldete Erfolg, ohne etwas zu tun: Der Befehl fehlte im Kern. Jetzt wird der Loader neu installiert und die Bibliotheken werden geprüft; ein Fehlschlag wird als Fehlschlag gemeldet.
- Eine fehlgeschlagene Loader-Installation legte still eine Vanilla-Instanz an. Jetzt bricht das Anlegen mit einer Meldung ab.
- Im Dev-Build blieb die Oberfläche auf dem Dashboard stehen: Ein Klick auf einen Tab wechselte die Markierung, aber nicht die Ansicht. Der Wechsel funktioniert wieder.
- Die Microsoft-Anmeldung in den Einstellungen meldet Fehler jetzt, statt still zu scheitern; ein weiteres Konto verdrängt die vorhandenen nicht mehr.
- Die Anmeldung öffnet den Browser wieder: Windows meldete beim Anmeldeversuch „Die Datei "\" wurde nicht gefunden“, weil `cmd` die Adresse mit maskierten Anführungszeichen bekam und die Anmeldung danach ins Leere wartete.
- Die CurseForge-Suche meldete fälschlich, CurseForge sei nicht verfügbar, obwohl der Kern lief.
- Der Rust-Kern legt seine Einstellungen in `core.json` ab und überschreibt `settings.json` nicht mehr, sodass Theme, Sprache und CurseForge-Key der Oberfläche erhalten bleiben.
- Instanzen aus der Zeit vor dem Rust-Umbau fehlten in der Liste: Der Kern durchsucht jetzt auch den Spielordner der Vorgänger-App und startet diese Profile mit ihren eigenen Versionen, Libraries und ihrem Mod-Ordner.
- Der Kosmetik-Shop war ohne GitHub-Verbindung leer.
- Bilder ließen sich nicht hochladen: Der Rust-Kern kannte den Befehl zum Einlesen der Bilddatei nicht. Instanzbilder und Screenshots erscheinen jetzt wieder.
- Der Launcher erkennt die Inhalte einer Instanz jetzt selbst: Mods, Ressourcenpakete und Shader werden über ihren Modrinth-Hash oder CurseForge-Fingerprint zugeordnet und zeigen Name, Version, Quelle und Cover. „Lokal“ steht nur noch bei Dateien, die wirklich unbekannt sind.
- Forge geht jetzt auch: Eine Instanz mit Forge oder ein importiertes Pack, das Forge verlangt, installiert den Loader über den offiziellen Installer in ein Profil wie `1.20.1-forge-47.4.0`.
- Ein Rechtsklick öffnet nicht mehr das Seitenmenü der WebView mit Aktualisieren, Drucken und Untersuchen; Textfelder behalten ihres.
- Server-Pings gehen wieder: Die Brücke zum Rust-Core hat die Serveradresse unterschlagen, deshalb kam jede Abfrage ohne Adresse an.
- Die Cosmetics-Vorschau blieb weiß, wenn weder ein Konto noch eine lokale Skin-Datei vorhanden war; jetzt greift die mitgelieferte Skin, und auch eine fehlgeschlagene Skin-Textur fällt darauf zurück.
- Mojang liefert Skin-Adressen über `http`; der Launcher lädt sie jetzt über `https`, damit die WebView die Textur nicht blockiert.

### New

- The big cut: the launcher runs entirely on Rust and Tauri. The Electron shell is gone, there is no Node or Chromium underneath any more; launching, sign-in, instances, mods, modpacks, downloads, cosmetics and settings run in the Rust core, and the interface talks to it through Tauri commands.
- Installers are back for Windows, macOS and Linux: MSI and NSIS on Windows, DMG on macOS, DEB, RPM and AppImage on Linux, each with its own icon.
- CurseForge is fully usable in the Rust build: search, read the project page, pick a version and install; an API key stored in the UI is picked up.
- Modpack installs ask for the Minecraft version before downloading when the pack offers several; a single-version pack automatically takes the newest matching one.
- The cosmetics shop carries its catalog with it, so it stays populated even when GitHub is unreachable.
- Cosmetic packages now reach every instance: installing places them in the instance's `bamboo/cosmetics`, deleting takes them back out.
- Under *Customize → Cosmetics*, "Automatic in instances" lets you switch off per instance whether it receives the packages. Excluded instances get nothing new and lose their copies; packages you built yourself stay put.
- The game options now actually reach the game: render distance, field of view, GUI scale, volumes, chat, accessibility and the key binds are written to the instance's `options.txt` on every start.
- Profiles can be exported and imported again: as a Bamboo `.zip` or a `.mrpack`, with a preview before the import and selectable content types.
- Finished instances from Prism/MultiMC, the CurseForge App and the Modrinth App can be taken over: the launcher reads the source, Minecraft version and loader from the folder, copies only the selected content and installs the loader itself. If you want, the pack can go into an existing instance; existing files and worlds are never overwritten.
- CurseForge modpacks (a ZIP with `manifest.json`) import too: the launcher reads the loader from the manifest, downloads every mod through its project and file ID and records it as CurseForge content in the ledger.
- Quilt is a first-class loader: the launcher installs it from Quilt Meta, writes its launch profile, updates it, and imports modpacks that require Quilt.
- Imported packs can be updated: in the instance settings under *Advanced → Maintenance* you pick the new pack file. The launcher matches project and file IDs, downloads only changed mods, removes what the pack no longer ships and leaves your own mods alone.
- Clone, repair and desktop shortcut work again; the shortcut starts the instance directly.
- New views with real data: an instance's worlds, screenshots to delete and open, statistics read from the save files, and a server ping in the multiplayer tab.
- The skin editor stores locally and uploads to Mojang; capes can be picked from the account's own profile.
- The crash analysis recognises low memory, old Java, missing dependencies, duplicate mods, mixin failures and corrupt JARs, and offers matching fixes including undo.
- Every start checks the instance's mods first: duplicate mods, missing dependencies and mods built for another loader or Minecraft version show up in a dialog. Single files can be disabled right there, and starting anyway stays a deliberate choice.
- Updates now happen inside the launcher: "Check for updates" fetches and verifies the new version in the background, "Restart now" applies it and starts the launcher again. No installer download needed.
- Before every modpack update, version switch and import the launcher backs up the instance's worlds and config; the newest backups are kept and older ones pruned automatically.
- Under *Instance settings → Advanced → Backups* you see the backups, can create one by hand, restore one or delete it. A restore keeps files the backup does not know about.
- Without a Microsoft account and without a local skin, the cosmetics preview shows a bundled default skin, so packages can be judged before signing in.

### Better

- Multiple Microsoft accounts: connect more accounts, switch between them and remove single ones again; a pending sign-in can be cancelled.
- Modpack installs retry missing files in a second pass instead of discarding the whole pack.
- The import checks every override file after extracting and rewrites the missing ones, so FancyMenu, Drippy and similar configurations no longer drop out now and then.
- Mods, resource packs, shaders and worlds from the overrides appear in the instance's content list after the import.
- The footer clears finished installs, imports and repairs by itself after a few seconds; errors stay until you close them.
- The page the browser shows after signing in now wears Bamboo's face: logo, a short message and one accent instead of the generic success card.
- Several instances at once: launching no longer overwrites the natives of a Minecraft version that is already running, and an already running instance cannot be started twice by accident.
- The chosen in-game language now actually reaches the game: the launcher writes it to the instance's `options.txt` on every start, including modpacks that use YOSBR.
- The launcher remembers its window size, position and maximized state, so a restart brings it back the same way.
- Several running instances share one slot in the footer: they take turns every few seconds with a short motion, small dots show how many are running, and hovering pauses the rotation.
- Fullscreen launch is now reliable: the launcher writes the flag to `options.txt` on every start instead of trusting whatever the game saved last.
- "Add content" in one of an instance's content tabs opens the browser on exactly that section again, even after an earlier visit; the selection no longer stays on the content type browsed last. Opening the same section twice rebuilds the browser instead of leaving it on the old tab.
- The update check asks for the state of every file in two batched requests instead of fetching a version list per mod.
- The window size is remembered while the game runs, not only on a clean close, so an aborted dev start no longer loses it. A minimized window never stores a 0×0 size.
- Instances in the game folder's `profiles` folder now show up even when the previous app's root file is missing or points somewhere else.
- The check before launch no longer reports false gaps: libraries the loader itself provides, and libraries a mod bundles as jar-in-jar, now count as present.

### Fixed

- "Repair" reported success without doing anything: the command was missing in the core. It now reinstalls the loader and checks the libraries, and a failure is reported as one.
- A failed loader install silently created a vanilla instance. Creating now stops with a message instead.
- In the dev build the UI stayed on the dashboard: clicking a tab changed the marker but not the view. Switching works again.
- Microsoft sign-in in Settings now reports failures instead of failing silently; an additional account no longer replaces the existing ones.
- Sign-in opens the browser again: Windows reported a missing file on every sign-in attempt because `cmd` received the URL with escaped quotes, leaving the sign-in waiting for nothing.
- CurseForge search wrongly reported CurseForge as unavailable even though the core was running.
- Instances from before the Rust port were missing from the list: the core now also scans the previous app's game folder and launches those profiles with their own versions, libraries and mod folder.
- The Rust core keeps its settings in `core.json` and no longer overwrites `settings.json`, so the UI's theme, language and CurseForge key survive.
- The cosmetics shop was empty without a GitHub connection.
- Images could not be uploaded: the Rust core did not know the command that reads the image file. Instance images and screenshots show up again.
- The launcher now identifies an instance's content itself: mods, resource packs and shaders are matched to Modrinth or CurseForge by hash or fingerprint and show name, version, source and cover. Files no store knows still get their name and version from the jar, so "Local" only appears where a file has neither.
- Imported packs list their content immediately: the core reads the folders and the jar metadata instead of returning an empty list.
- Forge joins Fabric and NeoForge: an instance created with Forge, or a pack that requires it, installs the loader through the official installer into a profile like `1.20.1-forge-47.4.0`.
- A right click no longer opens the WebView page menu with reload, print and inspect; text fields keep theirs.
- Server pings work again: the bridge to the Rust core dropped the server address, so every request arrived without one.
- The cosmetics preview stayed white when neither an account nor a local skin file existed; the bundled skin now takes over, and a failed skin texture falls back to it too.
- Mojang hands out skin URLs over `http`; the launcher now loads them over `https`, so the WebView no longer blocks the texture.

## 0.2.4 - 2026-11-07

### Neu

- Mehrere Microsoft-Konten: weitere Konten verbinden, zwischen ihnen wechseln und einzelne wieder entfernen.
- Eigener Statistik-Tab in den Instanz-Einstellungen mit Spielzeit, Sitzungen, Größe und Inhalten.
- Instanzbild lässt sich direkt über das Bild im Kopf der Einstellungen ändern, inklusive der Launcher-Vorlagen.

### Besser

- Kosmetik-Shop: alle Pakete haben ein einheitliches 3D-Vorschaubild.
- Cosmetics-Hinweis steht als eigener Block neben der Vorschau statt als Mini-Text am Rand; die Tour erklärt ihn.
- Spieloptionen: Die Tabs laufen nicht mehr in eine Scrollleiste, sondern brechen sauber um.
- Das Unendlich-Zeichen bei der Bildrate ist deutlich größer.
- Mod-Detailansicht innerhalb einer Instanz ist breiter, damit Beschreibung und Versionen lesbar sind.
- Tastaturbelegung nutzt die Labels des eingestellten Windows-Layouts, statt immer US-Layout.
- Skin-Vorschau zeigt Kopf-Cosmetics von vorne und Cape-/Rücken-Cosmetics von hinten.
- Mod-Updates einer Instanz laufen als Hintergrund-Aufgabe weiter, auch wenn man die Instanz verlässt.
- Instanz-Einstellungen aufgeräumt: keine doppelten Einträge für Name, Ordner, Inhalt, Reparieren und Exportieren.
- Toasts sind kürzer, zeigen bei Hover den vollen Text und bleiben stehen, solange der Zeiger darauf ist.
- Instanzerstellung blendet Modloader aus, für die es keine Version der gewählten Minecraft-Version gibt.

### Behoben

- Unter Cosmetics wird das Vanilla-Cape ausgeblendet, sobald ein Cape- oder Rücken-Cosmetic aktiv ist.
- Skin-Rendering zeigt Arm-Overlays und die Unterseite der Hände.
- Serverstatus großer Netzwerke wie Hypixel meldet nicht mehr fälschlich offline.
- Shader-Liste zeigt keine `.txt`-Konfigurationsdateien mehr.
- Versionswechsel lädt die gewählte Version wirklich herunter; der Fortschritt erscheint nur noch in der Zeile der laufenden Version.
- „MC Lokal“ steht nur noch an Dateien, die weder Modrinth noch CurseForge kennt.

### New

- Multiple Microsoft accounts: connect more accounts, switch between them and remove single ones again.
- A dedicated statistics tab in the instance settings with playtime, sessions, size and content.
- The instance image can be changed by clicking the image in the settings header, including the launcher's own presets.

### Better

- Cosmetics shop: every pack has a matching 3D preview image.
- The cosmetics note is a proper block next to the preview instead of a tiny edge label; the tour explains it.
- Game options: the tabs wrap instead of squeezing into a scrollbar.
- The infinity sign for the framerate limit is much larger.
- The mod detail view inside an instance is wider, so description and versions stay readable.
- Keybinds use the labels of the configured Windows layout instead of always showing a US layout.
- The skin preview shows head cosmetics from the front and cape or back cosmetics from behind.
- Mod updates of an instance keep running in the background after leaving the instance.
- Instance settings cleaned up: no duplicate entries for name, folder, content, repair and export.
- Toasts are narrower, expand to the full text on hover and stay while the pointer is on them.
- Instance creation hides modloaders that have no version for the selected Minecraft version.

### Fixed

- The vanilla cape is hidden under Cosmetics as soon as a cape or back cosmetic is active.
- Skin rendering shows arm overlays and the underside of the hands.
- Server status for large networks such as Hypixel no longer reports them offline.
- The shader list no longer shows `.txt` config files.
- Version switching actually downloads the chosen version; progress only appears in the row of the running version.
- "MC Lokal" only appears on files neither Modrinth nor CurseForge knows.

## 0.2.3 - 2026-11-04

### Neu

- Neuer Tab „Anpassen“ mit einer Skin-Bibliothek: Skins hochladen, auswählen, umbenennen und löschen, Klassisch oder Slim wählen und direkt auf das Minecraft-Profil anwenden.
- Skins lassen sich per Drag & Drop auf die Bibliothek ziehen.
- Das Modell (Klassisch oder Slim) lässt sich pro lokalem Skin umschalten.
- Die Bamboo-Cosmetics-Mod wird vor jedem Start automatisch in die Instanz gelegt, auf Wunsch in der neuesten Version direkt aus dem Release.
- Der Kosmetik-Shop zeigt Vorschaubilder direkt im Tab.

### Besser

- Lokale Skins laden nach einem Neustart zuverlässig.
- Einstellungen aus dem Launcher landen auch nach dem ersten Spielstart wieder in `options.txt`.
- Die Oberfläche wird mit `strict: true` typgeprüft.
- Fenster, Dialoge, Screenshots, Einstellungen, die Instanzordner-Regeln, Versionswechsel/Reparatur, Modpack-Installation sowie Profil-Export/Import liegen in eigenen Main-Prozess-Modulen statt in `main.js`.
- Fortschritt langer Aufgaben läuft über einen gemeinsamen Sender; nicht erreichbare Alt-Kanäle und der unbenutzte Zip-Modpack-Schreiber sind entfernt.
- Darstellung, Mod-Ergebniszeile und Weltliste der Instanz sind eigene Bausteine; der Instanz-Größen-Cache liegt in einem eigenen Modul.

### Behoben

- Grafik- und Steuerungseinstellungen wurden nach dem ersten Minecraft-Start stillschweigend ignoriert.
- Eine Release-Jar für eine andere Minecraft-Version konnte in einer 26.3-Instanz landen.
- Das Löschen einer Instanz prüft den Ordnernamen und meldet einen Fehler, statt Erfolg anzuzeigen, wenn der Ordner bleibt.
- Jeder Handler, der eine Instanz öffnet, löscht oder beschreibt, prüft den Ordnernamen: `..` und absolute Pfade kommen nicht mehr in ein anderes Verzeichnis.
- Der Mod-Download schreibt keine Datei mehr unter einem Namen, den eine API-Antwort liefert.
- Ein Modpack-Export als `.mrpack` läuft ausschließlich über den Core.
- Die Instanzliste wird atomar gespeichert. Eine unlesbare `profiles.json` wird als Kopie gesichert statt beim nächsten Speichern durch eine leere Liste ersetzt.
- Die Instanzgrößen werden im Hintergrund ermittelt, statt beim Speichern jede Datei jeder Instanz zu zählen.
- Nach einem fehlgeschlagenen Start zeigt Discord wieder den Launcher statt dauerhaft „Starting…“.
- Eine laufende Instanz lässt sich nicht mehr löschen; der Fehler erscheint als Hinweis, statt die Instanz halb zu entfernen.
- Wird eine laufende Instanz umbenannt, ziehen Start-Registry und Core-Register mit.
- Anlegen, Klonen und Löschen einer Instanz aktualisieren sofort das Core-Register, damit Update-Prüfung und Kosmetik-Spiegel ohne Neustart stimmen.
- Jedes Speichern der Instanzliste gleicht Name, Version und Loader mit dem Core-Register ab. Eine Änderung kann dort nicht mehr veralten.
- Fehlermeldungen kommen über stabile Codes in die englische Oberfläche statt als deutscher Rohtext.
- Fehler beim Import, Export, bei der Modpack-Installation und beim lokalen Hochladen erscheinen auf Englisch, statt den deutschen Satz des Main-Prozesses zu zeigen.
- Die Pfadprüfung beim Hashen von Inhaltsdateien vergleicht mit Pfadtrenner, nicht mit einer rohen Zeichenkette.

### New

- New “Customize” tab with a skin library: upload, select, rename and delete skins, choose classic or slim, and apply them directly to the Minecraft profile.
- Skins can be dragged and dropped onto the library.
- The model (classic or slim) can be switched per local skin.
- The Bamboo Cosmetics mod is placed into the instance before every start, in the newest release build when one is available.
- The cosmetics shop shows preview images right in the tab.

### Better

- Local skins now reload reliably after a restart.
- Launcher settings reach `options.txt` again after the first game start.
- The UI is type-checked with `strict: true`.
- Window chrome, dialogs, screenshots, settings, the instance-folder rules and version switch/repair live in their own main-process modules instead of `main.js`.

### Fixed

- Graphics and control settings were silently ignored after the first Minecraft start.
- A release jar for a different Minecraft version could land in a 26.3 instance.
- Deleting an instance validates the folder name and reports a failure instead of "deleted" when the folder stays.
- Every handler that opens, deletes or writes an instance validates the folder name: `..` and absolute paths can no longer escape it.
- The mod download writes no file under a name taken from an API response.
- Exporting a modpack as `.mrpack` runs through the core only.
- The instance list is written atomically. An unreadable `profiles.json` is kept as a copy instead of being replaced by an empty list on the next save.
- Instance sizes are measured in the background instead of counting every file on every save.
- After a failed launch Discord shows the launcher again instead of staying on "Starting…".
- A running instance can no longer be deleted; the error is shown instead of removing it halfway.
- Renaming a running instance moves the launch registry and the core register along.
- Creating, cloning and deleting an instance updates the core register immediately, so update checks and the cosmetics mirror are correct without a restart.
- Every save of the instance list copies name, version and loader into the core register, so an edit there can no longer go stale.
- Errors reach the English UI through stable codes instead of raw German text.
- Import, export, modpack install and local upload failures are shown in English instead of the main process's German sentence.
- Content-file hashing checks the path with a separator instead of a raw prefix.

## 0.2.2 - 2026-10-31

### Neu

- Neun Themes zur Auswahl: Bamboo Forest, End City, Snowy Lands, Nether Fortress, Obsidian Portal, Warden Valley, Copper Trials, Underwater Paradise und Cherry Blossom — dazu ein Custom-Modus mit eigener Farbe, eigenem Bild und Effekt-Reglern.
- Statistiken über alle Instanzen: Spielzeit, abgebaute und gesetzte Blöcke, Strecken, Mobs und Tode. Die Spielzeit bleibt erhalten, auch wenn du eine Instanz löschst.
- Mod-Details mit Beschreibung, Metadaten, Versionswechsel und „Im Browser öffnen" direkt neben den anderen Aktionen.
- Die Versionsliste im Mod-Browser zeigt Installationsfortschritt und „installiert" — eine andere Version ersetzt die alte, statt sie zu verdoppeln.

### Besser

- Einstellungen neu sortiert: Launcher, In-Game und System als Untertitel, Java & Speicher, Spieloptionen und Key-Binds als eigene Tabs. Vollbild und Mausempfindlichkeit wirken jetzt wirklich beim Start.
- Instanz-Kopfzeile aufgeräumt: Updates sind der auffälligste Knopf und nennen die Mods mit Update, Hochladen ist ein Icon, Neu laden ein leiser Knopf.
- Mods, Inhalte und Instanzen sind nach Namen sortiert.
- Import ohne Java-Meldung — Java wird beim Start geprüft — und das Import-Fenster lässt sich schließen, während es weiterläuft.
- Eigene Mods aktivieren zeigt vorher eine Warnung, entsperrt danach alles und verschwindet dauerhaft.
- Der Mod-Browser merkt sich Seite und Position, wenn du eine Instanz öffnest.

### Behoben

- Die Großansicht eines Screenshots wird oben nicht mehr abgeschnitten.
- Der Server-Status aktualisiert nur noch auf Knopfdruck, ist schneller und zeigt keinen Ping mehr.

### Entfernt

- Das Mehrspieler-Sharing samt Einladungen und Join-Links.
- Der Punkt am Skin im Kontomenü.

### New

- Nine themes to pick from: Bamboo Forest, End City, Snowy Lands, Nether Fortress, Obsidian Portal, Warden Valley, Copper Trials, Underwater Paradise and Cherry Blossom — plus a Custom mode with your own colour, image and effect sliders.
- Statistics across every instance: playtime, blocks broken and placed, distances, mobs and deaths. Playtime survives deleting an instance.
- Mod details with description, metadata, version switching and "open in browser" next to the other actions.
- The version list in the mod browser shows install progress and "installed" — picking another version replaces it instead of adding a second copy.

### Better

- Settings regrouped: Launcher, In-Game and System as subtitles, with Java & Memory, Game Options and Key-Binds as their own tabs. Fullscreen and mouse sensitivity now actually apply on launch.
- Instance header cleaned up: updates are the prominent action and name the mods with updates, upload is an icon, reload is a quiet button.
- Mods, content and instances sort by name.
- Import no longer mentions Java — it is checked on launch — and the import window can be closed while it keeps running.
- Enabling custom mods warns first, then unlocks everything and hides the notice for good.
- The mod browser remembers its page and position when you open an instance.

### Fixed

- The screenshot lightbox header is no longer clipped at the top.
- Server status refreshes on demand only, faster, and no longer shows ping.

### Removed

- The multiplayer sharing feature, including invites and join links.
- The skin status dot in the account menu.
