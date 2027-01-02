/**
 * Inhalte der Shopseiten im Store: Bilder, Trailer, Texte und Eckdaten je Spiel.
 *
 * Die Bilder liegen im Launcher selbst (`src/assets/store/<spiel>/`), damit die Seite auch ohne Netz und ohne
 * gelockerte Inhaltsrichtlinie (CSP) funktioniert. Ein Trailer darf mitgeliefert sein oder von
 * `https://grimoire-interactive.de` kommen (siehe `media-src` in `tauri.conf.json`), sonst nichts.
 *
 * Ein neues Spiel bekommt hier einen Eintrag unter seinem Repo-Namen. Spiele ohne Eintrag zeigen eine schlichte
 * Seite aus Deckbild und Katalogbeschreibung.
 */
import ashenKampf from './assets/store/ashen-crown/kampf.webp';
import ashenHeld from './assets/store/ashen-crown/held.webp';
import ashenSkilltree from './assets/store/ashen-crown/skilltree.webp';
import ashenWerkstatt from './assets/store/ashen-crown/werkstatt.webp';
import ashenGebiete from './assets/store/ashen-crown/gebiete.webp';
import ashenSchrein from './assets/store/ashen-crown/schrein.webp';
import archivBanner from './assets/store/archiv-des-vergessens/banner.webp';
import archivForschung from './assets/store/archiv-des-vergessens/forschung.webp';
import archivKarte from './assets/store/archiv-des-vergessens/karte.webp';
import archivKodex from './assets/store/archiv-des-vergessens/kodex.webp';
import archivRituale from './assets/store/archiv-des-vergessens/rituale.webp';
import archivKristall from './assets/store/archiv-des-vergessens/kristall.webp';
import archivWaechter from './assets/store/archiv-des-vergessens/waechter.webp';
import thalmyraArtwork from './assets/store/thalmyra/artwork.webp';
import thalmyraGasse from './assets/store/thalmyra/gasse.webp';
import thalmyraSpielansicht from './assets/store/thalmyra/spielansicht.webp';
import thalmyraEmberford from './assets/store/thalmyra/emberford.webp';
import thalmyraPolarlicht from './assets/store/thalmyra/polarlicht.webp';
import thalmyraInventar from './assets/store/thalmyra/inventar.webp';
import thalmyraFirnhag from './assets/store/thalmyra/firnhag.webp';

/** Ein Bild oder Trailer im Karussell. */
export type StoreMedia =
  | { type: 'image'; src: string; alt: string; caption?: string }
  | { type: 'video'; src: string; poster: string; alt: string; caption?: string };

export interface StoreFact {
  label: string;
  value: string;
}

export interface StorePageContent {
  /** Ein Satz unter dem Titel. */
  tagline: string;
  /** Entwicklungsstand, z. B. „Öffentliche Alpha“. */
  status: string;
  tags: string[];
  media: StoreMedia[];
  /** Absätze unter „Über dieses Spiel“. */
  about: string[];
  highlights: string[];
  facts: StoreFact[];
  /** Hinweis unter dem Karussell, z. B. dass Bilder Konzeptgrafik sind. */
  mediaNote?: string;
}

const PAGES: Record<string, StorePageContent> = {
  'ashen-crown': {
    tagline: 'Ein Idle-RPG in dunkler Fantasy: Der Kampf läuft von selbst, deine Entscheidungen formen den Abstieg.',
    status: 'Öffentliche Alpha',
    tags: ['Idle-RPG', 'Dark Fantasy', 'Einzelspieler', 'Beute', 'Deutsch & Englisch'],
    media: [
      { type: 'image', src: ashenKampf, alt: 'Kampf in der Arena von Ashen Crown', caption: 'Kampf: Arena, Lebensbalken und Schadenszahlen' },
      { type: 'image', src: ashenHeld, alt: 'Heldenübersicht mit Werten und Ausrüstung', caption: 'Held, Ausrüstung und Inventar' },
      { type: 'image', src: ashenSkilltree, alt: 'Der Runenbaum mit seinen Knoten', caption: 'Der Runenbaum mit 217 Knoten' },
      { type: 'image', src: ashenWerkstatt, alt: 'Die Werkstatt mit Ausrüstungsliste', caption: 'Werkstatt: Ausrüstung verbessern und umschmieden' },
      { type: 'image', src: ashenGebiete, alt: 'Die Gebietsübersicht eines Kontinents', caption: 'Gebiete: Kampagnenfortschritt und Aschentiefen' },
      { type: 'image', src: ashenSchrein, alt: 'Der Schrein als Mittelpunkt des Spiels', caption: 'Der Schrein, von dem aus alles beginnt' },
    ],
    about: [
      'Du erwachst in der Asche. Der Kampf läuft von selbst, die Entscheidungen sind deine.',
      'Ashen Crown ist ein Idle-RPG in dunkler Fantasy: Erjage Kreaturen, sammle Asche, schmiede deinen Helden und steige Gebiet für Gebiet tiefer, bis am Ende der Leere die Aschenkrone selbst auf dich wartet.',
      'Fünf Kontinente mit je zehn Gebieten führen durch die Kampagne, dahinter liegen die endlosen Aschentiefen. Bis zu acht Stunden kämpft dein Held weiter, während du weg bist.',
    ],
    highlights: [
      'Kampf und Gebiete: 50 Gebiete mit eigenen Gegnern, nach 30 Siegen erscheint der Boss.',
      'Der Runenbaum: 217 Knoten, vier Pfade und zwölf Keystones mit echten Abwägungen.',
      'Beute und Inventar: sieben Slots, fünf Seltenheiten und Werte, die bei jedem Stück neu gewürfelt werden.',
      'Die Werkstatt: Ausrüstung verstärken, umschmieden und Meisterschaften neu würfeln.',
      'Kronenasche: Nach der Krone beginnt die Meta-Ebene mit Vermächtnis-Titeln.',
    ],
    facts: [
      { label: 'Genre', value: 'Idle-RPG' },
      { label: 'Modus', value: 'Einzelspieler' },
      { label: 'Preis', value: 'Kostenlos, mit Grimoire-Konto' },
      { label: 'Plattform', value: 'Windows (64 Bit)' },
      { label: 'Sprachen', value: 'Deutsch, Englisch' },
    ],
  },
  'archiv-des-vergessens-2': {
    tagline: 'Ein Incremental-RPG darüber, was die Welt vergisst und was sie bewusst zu vergessen wählt.',
    status: 'Frühe Alpha',
    tags: ['Incremental-RPG', 'Einzelspieler', '2D', 'Offline-Fortschritt', 'Deutsch & Englisch'],
    media: [
      { type: 'image', src: archivBanner, alt: 'Eine Gestalt vor einem leuchtenden Siegel in einer dunklen Bibliothek', caption: 'Das Archiv' },
      { type: 'image', src: archivForschung, alt: 'Ansicht der Forschung mit Fragmenten und Analyse', caption: 'Forschung' },
      { type: 'image', src: archivKarte, alt: 'Karte der Welt mit markierten Orten', caption: 'Karte' },
      { type: 'image', src: archivKodex, alt: 'Der Kodex mit seinen Einträgen', caption: 'Kodex' },
      { type: 'image', src: archivRituale, alt: 'Ritualkreis mit eingesetzten Fragmenten', caption: 'Rituale' },
      { type: 'image', src: archivKristall, alt: 'Eine Halle mit goldenen Kristallen', caption: 'Szene aus dem Vorspann der Story-Kämpfe' },
      { type: 'image', src: archivWaechter, alt: 'Eine Gestalt vor einem großen Tor', caption: 'Szene aus dem Vorspann der Story-Kämpfe' },
    ],
    mediaNote: 'Die Bilder sind Konzeptgrafiken und Szenen aus der Entwicklung. Das Spiel ist eine frühe Alpha und kann anders aussehen.',
    about: [
      'Archiv des Vergessens ist ein Incremental-Spiel, bei dem das Rollenspiel an erster Stelle steht. Im Zentrum steht ein einzelner Held: kein Team, keine Party, nur du, deine Entscheidungen und eine Welt, die sich merkt, was andere vergessen.',
      'Du wählst eine von vier Klassen: Krieger des Lichts, Erzmagier, Schattenläufer oder Hüter des Archivs. Der Kampf läuft automatisch und ohne Würfelglück. Du entscheidest vor dem Kampf über Ausrüstung, Fertigkeiten und deinen Pfad.',
      'Während du weg bist, läuft die Welt weiter. Handwerk, Fertigkeiten und Weltentwicklung greifen ineinander, und Entscheidungen in der Geschichte haben Folgen.',
    ],
    highlights: [
      'Ein Held, vier Klassen und ein eigener Fertigkeitenbaum.',
      'Automatischer Kampf ohne Zufall: Die Vorbereitung entscheidet.',
      'Fortschritt auch dann, wenn das Spiel geschlossen ist.',
      'Geschichte mit Verzweigungen und zwei Affinitäten, Aethel und Lethe.',
      'Schmiede, Handwerk, Reliktjagd, Kodex und ein Clan aus Spielfiguren.',
    ],
    facts: [
      { label: 'Genre', value: 'Incremental-RPG' },
      { label: 'Modus', value: 'Einzelspieler, Spielstände bleiben lokal' },
      { label: 'Preis', value: 'Kostenlos, mit Grimoire-Konto' },
      { label: 'Plattform', value: 'Windows (64 Bit)' },
      { label: 'Sprachen', value: 'Deutsch, Englisch' },
    ],
  },
  thalmyra: {
    tagline: 'Forge Your Own Legend: ein Voxel-Fantasy-RPG in einer Welt, die du verändern kannst.',
    status: 'Frühe Version, spielbar',
    tags: ['Voxel-Sandbox-RPG', 'Third-Person', 'Einzelspieler', 'Deutsch & Englisch'],
    media: [
      { type: 'image', src: thalmyraGasse, alt: 'Eine Gasse in Emberford mit Laternen, Holzhäusern und Kopfsteinpflaster', caption: 'Eine Gasse in Emberford' },
      { type: 'image', src: thalmyraSpielansicht, alt: 'Die Spielfigur in Rüstung in Emberford, mit kleiner Karte, Kompass, Lebens- und Ausdauerleiste', caption: 'Unterwegs in der Stadt' },
      { type: 'image', src: thalmyraEmberford, alt: 'Die ummauerte Stadt Emberford von oben, mit Fluss, Hügeln und Wäldern bis zum Horizont', caption: 'Emberford von oben' },
      { type: 'image', src: thalmyraPolarlicht, alt: 'Verschneite Hügel mit Tannen unter Sternen und grünem Polarlicht', caption: 'Polarlicht über den Sternhöhen' },
      { type: 'image', src: thalmyraInventar, alt: 'Das Inventar mit der Spielfigur in Rüstung, Werten und Gegenständen', caption: 'Inventar und Ausrüstung' },
      { type: 'image', src: thalmyraFirnhag, alt: 'Das Dorf Firnhag mit verschneiten Dächern vor einem Berg', caption: 'Firnhag im Schnee' },
      { type: 'image', src: thalmyraArtwork, alt: 'Artwork: eine Gestalt mit rotem Umhang blickt neben einer Katze auf ein Tal mit Dorf und Burg', caption: 'Titelbild (Artwork)' },
    ],
    mediaNote: 'Die Spielbilder zeigen eine frühe Version und können sich noch ändern. Das Titelbild ist Artwork, keine Spielszene.',
    about: [
      'THALMYRA ist ein Voxel-Fantasy-Sandbox-RPG in der dritten Person. Du erkundest eine endlose, veränderbare Welt mit 17 Biomen, Höhlen, Wasser, Lava und Wetter, baust Rohstoffe ab, fertigst Werkzeuge und Ausrüstung, bestellst Felder, züchtest Tiere und überstehst die Nacht. In allen neun Gebieten wartet ein Dungeon mit eigenem Boss.',
      'Du wählst keine Klasse, du wirst, was du spielst. Sechs Wege wachsen durch das, was du tust, von Schild und Zweihänder über Bogen und Fallen bis zu Elementar- und Heilmagie.',
      'Die Welt heißt „The Shattered Realms“. Fünf Fraktionen merken sich dein Handeln, und die Hauptgeschichte führt durch vier Kapitel bis zu einem Ende, das deinen Entscheidungen folgt. THALMYRA ist eine frühe Version: Systeme und Inhalte werden sich noch ändern.',
    ],
    highlights: [
      'Eigene Legende: keine vorgeschriebene Rolle, die Hauptgeschichte ist kein Zwang.',
      'Du wirst, was du spielst: Fortschritt entsteht aus Nahkampf, Fernkampf, Fallen, Magie und Heilung.',
      'Veränderbare Welt: abbauen, bauen und herstellen in prozedural erzeugtem Gelände.',
      'Eine Welt mit Gedächtnis: Fraktionen und Figuren reagieren auf dein Handeln.',
    ],
    facts: [
      { label: 'Genre', value: 'Voxel-Sandbox-RPG' },
      { label: 'Modus', value: 'Einzelspieler' },
      { label: 'Preis', value: 'Kostenlos, mit Grimoire-Konto' },
      { label: 'Plattform', value: 'Windows 10/11 (64 Bit)' },
      { label: 'Sprachen', value: 'Deutsch, Englisch' },
      { label: 'Steuerung', value: 'Maus und Tastatur, Controller' },
    ],
  },
};

/** Shopseiten-Inhalt zu einem Katalogeintrag (nach Repo-Name), sonst `null`. */
export function storePageFor(repoName: string): StorePageContent | null {
  return PAGES[repoName.toLowerCase()] ?? null;
}

/** Nur diese Quellen darf ein Trailer haben: mitgeliefert (gleicher Ursprung) oder die eigene Website. */
export function isAllowedVideoSrc(src: string, origin: string = window.location.origin): boolean {
  try {
    const url = new URL(src, origin);
    return url.origin === origin || url.origin === 'https://grimoire-interactive.de';
  } catch {
    return false;
  }
}
