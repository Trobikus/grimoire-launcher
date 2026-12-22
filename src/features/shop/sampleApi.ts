import type { ShopApi, ShopItem } from './types';

/** Beispieldaten für die Vorschau. Kein Netzwerk, kein Kauf. */
const ITEMS: ShopItem[] = [
  {
    id: 'grimoire.ashen-crown.cosmetic.ember-knight',
    gameId: 'grimoire.ashen-crown',
    gameTitle: 'Ashen Crown',
    title: 'Glutritter-Set',
    description: 'Glühende Rüstungsoptik und Ascheschweif für deinen Helden.',
    priceCents: 499,
    tint: ['#7a2e12', '#1a0d08'],
    contents: ['Rüstungsoptik „Glutritter“', 'Waffen-Effekt „Aschefunken“', 'Titel „Der Glühende“'],
    owned: false,
  },
  {
    id: 'grimoire.ashen-crown.cosmetic.ash-banner',
    gameId: 'grimoire.ashen-crown',
    gameTitle: 'Ashen Crown',
    title: 'Aschenbanner-Pack',
    description: 'Eigene Banner und ein Rahmen für dein Profil.',
    priceCents: 299,
    tint: ['#5a4a1e', '#14110a'],
    contents: ['3 Banner', 'Profilrahmen „Aschenkrone“'],
    owned: true,
  },
  {
    id: 'grimoire.archiv-des-vergessens.cosmetic.scholar',
    gameId: 'grimoire.archiv-des-vergessens',
    gameTitle: 'Archiv des Vergessens',
    title: 'Gelehrten-Gewand',
    description: 'Tinte, Pergament und ein Hauch Vergessen: Gewand für deine Figur.',
    priceCents: 399,
    tint: ['#2b3a5e', '#0c0f18'],
    contents: ['Gewand „Gelehrter“', 'Lichtschein „Kerzenflamme“'],
    owned: false,
  },
  {
    id: 'grimoire.archiv-des-vergessens.cosmetic.ink-pack',
    gameId: 'grimoire.archiv-des-vergessens',
    gameTitle: 'Archiv des Vergessens',
    title: 'Tintenfluss-Pack',
    description: 'Neue Schriftzüge und Seitenränder im Tagebuch.',
    priceCents: 249,
    tint: ['#3c2b5e', '#100c18'],
    contents: ['4 Schriftzüge', '2 Seitenränder'],
    owned: false,
  },
];

export const sampleShopApi: ShopApi = {
  listItems: async () => ITEMS,
  startCheckout: async () => {
    throw new Error('Der Shop ist noch nicht freigeschaltet.');
  },
};
