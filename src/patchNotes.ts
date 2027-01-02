/**
 * Patchnotizen lesen: macht aus dem Markdown-Text eines Releases einfache Bausteine (Überschrift, Absatz, Liste,
 * Code, Zitat), die die Oberfläche als React-Elemente zeichnet. Es entsteht nie HTML aus dem Text: HTML-Tags,
 * Bilder und Linkziele werden entfernt, übrig bleibt lesbarer Text mit einfacher Formatierung.
 * Reine Logik ohne Oberfläche (tests/patchNotes.test.ts).
 */

export interface Inline {
  text: string;
  bold?: boolean;
  italic?: boolean;
  code?: boolean;
}

export interface ListItem {
  /** Einrückung: 0 = oberste Ebene. */
  depth: number;
  inlines: Inline[];
}

export type Block =
  | { kind: 'heading'; level: 1 | 2 | 3; inlines: Inline[] }
  | { kind: 'paragraph'; inlines: Inline[] }
  | { kind: 'quote'; inlines: Inline[] }
  | { kind: 'list'; ordered: boolean; items: ListItem[] }
  | { kind: 'code'; text: string }
  | { kind: 'rule' };

const MAX_DEPTH = 3;
/** Platzhalter für maskierte Zeichen (`\*`): privater Unicode-Bereich, kommt in echtem Text nicht vor. */
const ESCAPE_BASE = 0xe000;
const ESCAPABLE = '\\`*_{}[]()#+-.!>~|<';

function maskEscapes(text: string): string {
  return text.replace(/\\([\\`*_{}[\]()#+\-.!>~|<])/g, (_, ch: string) => String.fromCharCode(ESCAPE_BASE + ESCAPABLE.indexOf(ch)));
}

function unmaskEscapes(text: string): string {
  return text.replace(/[\ue000-\ue01f]/g, (ch) => ESCAPABLE[ch.charCodeAt(0) - ESCAPE_BASE] ?? '');
}

/** Entfernt, was nie angezeigt wird: Bilder, Linkziele, HTML. Der sichtbare Text bleibt. */
function plainify(text: string): string {
  return (
    text
      // Bild mit Link außen herum, dann Bilder: nur der Alternativtext bleibt.
      .replace(/!\[([^\]]*)\]\((?:[^()\s]|\([^()]*\))*(?:\s+"[^"]*")?\)/g, '$1')
      // Links: [Text](Ziel) und [Text][ref] -> Text.
      .replace(/\[([^\]]+)\]\((?:[^()\s]|\([^()]*\))*(?:\s+"[^"]*")?\)/g, '$1')
      .replace(/\[([^\]]+)\]\[[^\]]*\]/g, '$1')
      // Autolinks <https://…> -> Adresse.
      .replace(/<((?:https?:\/\/|mailto:)[^>\s]+)>/g, '$1')
      .replace(/<br\s*\/?>/gi, '\n')
      // Übrige HTML-Tags verschwinden, ihr Inhalt bleibt.
      .replace(/<\/?[A-Za-z][^>]*>/g, '')
      .replace(/~~(.+?)~~/g, '$1')
  );
}

const EMPHASIS =
  /\*\*(?!\s)(.+?)(?<!\s)\*\*|__(?!\s)(.+?)(?<!\s)__|\*(?![\s*])([^*]+?)(?<!\s)\*|(?<![A-Za-z0-9_])_(?![\s_])([^_]+?)(?<!\s)_(?![A-Za-z0-9_])/g;

/** Platzhalter für Code-Stücke, solange Fett/Kursiv gesucht wird (Code darf darin stehen, bleibt aber wörtlich). */
const CODE_BASE = 0xe100;
const CODE_MARK = /[\ue100-\uf0ff]/;
const CODE_MARKS = /([\ue100-\uf0ff])/;

type Style = Pick<Inline, 'bold' | 'italic'>;

function emphasis(text: string, style: Style, codes: readonly string[], out: Inline[]): void {
  let last = 0;
  for (const match of text.matchAll(EMPHASIS)) {
    const index = match.index ?? 0;
    if (index > last) pushText(out, text.slice(last, index), style, codes);
    const bold = match[1] ?? match[2];
    if (bold !== undefined) emphasis(bold, { ...style, bold: true }, codes, out);
    else emphasis(match[3] ?? match[4] ?? '', { ...style, italic: true }, codes, out);
    last = index + match[0].length;
  }
  if (last < text.length) pushText(out, text.slice(last), style, codes);
}

/** Hängt Text an; Platzhalter darin werden wieder zu ihren Code-Stücken. */
function pushText(out: Inline[], raw: string, style: Style, codes: readonly string[]): void {
  for (const part of raw.split(CODE_MARKS)) {
    if (CODE_MARK.test(part)) push(out, codes[part.charCodeAt(0) - CODE_BASE] ?? '', { ...style, code: true });
    else push(out, unmaskEscapes(part), style);
  }
}

function push(out: Inline[], text: string, style: Pick<Inline, 'bold' | 'italic' | 'code'>): void {
  if (!text) return;
  const previous = out[out.length - 1];
  if (previous && Boolean(previous.bold) === Boolean(style.bold) && Boolean(previous.italic) === Boolean(style.italic) && Boolean(previous.code) === Boolean(style.code)) {
    previous.text += text;
    return;
  }
  const inline: Inline = { text };
  if (style.bold) inline.bold = true;
  if (style.italic) inline.italic = true;
  if (style.code) inline.code = true;
  out.push(inline);
}

/** Zerlegt eine Zeile (oder einen Absatz) in Textstücke mit Fett, Kursiv und Code. */
export function parseInline(source: string): Inline[] {
  const out: Inline[] = [];
  const codes: string[] = [];
  // Code zuerst herausnehmen: Darin gilt keine Formatierung (auch kein Backslash), und nichts wird entfernt.
  const withoutCode = source.replace(/[\ue000-\uf8ff]/g, '').replace(/(?<![\\`])(`+)(?!`)(.+?)(?<!`)\1(?!`)/gs, (whole, _ticks: string, body: string) => {
    if (codes.length >= 0xf0ff - CODE_BASE) return whole;
    codes.push(body.trim() || body);
    return String.fromCharCode(CODE_BASE + codes.length - 1);
  });
  const masked = maskEscapes(withoutCode);
  emphasis(plainify(masked), {}, codes, out);
  // Ränder säubern, damit entfernte Bilder/Tags keine losen Leerzeichen hinterlassen.
  if (out.length > 0) {
    if (!out[0].code) out[0].text = out[0].text.replace(/^\s+/, '');
    const lastInline = out[out.length - 1];
    if (!lastInline.code) lastInline.text = lastInline.text.replace(/\s+$/, '');
  }
  return out.filter((inline) => inline.text.length > 0);
}

const HEADING = /^ {0,3}(#{1,6})\s+(.*?)(?:\s+#+)?\s*$/;
const RULE = /^ {0,3}([-*_])(?:\s*\1){2,}\s*$/;
const ITEM = /^(\s*)(?:[-*+]|(\d{1,9})[.)])\s+(.*)$/;
const FENCE = /^ {0,3}(```+|~~~+)/;
const QUOTE = /^ {0,3}>\s?(.*)$/;
const TABLE_RULE = /^\s*\|?\s*:?-{2,}:?\s*(?:\|\s*:?-{2,}:?\s*)*\|?\s*$/;
/** GitHub hängt an automatisch erzeugte Notizen einen Vergleichslink; ohne anklickbare Links ist er nur Lärm. */
const FULL_CHANGELOG = /^\s*\**Full Changelog\**\s*:/i;

function indentDepth(indent: string): number {
  const width = indent.replace(/\t/g, '    ').length;
  return Math.min(MAX_DEPTH, Math.floor(width / 2));
}

function tableRow(line: string): string {
  return line
    .trim()
    .replace(/^\||\|$/g, '')
    .split('|')
    .map((cell) => cell.trim())
    .filter(Boolean)
    .join(' · ');
}

/** Markdown-Text eines Releases -> Bausteine für die Anzeige. Unbekanntes bleibt als Text erhalten. */
export function parsePatchNotes(markdown: string): Block[] {
  const lines = markdown
    .replace(/\r\n?/g, '\n')
    .replace(/<!--[\s\S]*?-->/g, '')
    .split('\n');
  const blocks: Block[] = [];
  let paragraph: string[] = [];
  let quote: string[] = [];
  let list: Extract<Block, { kind: 'list' }> | null = null;
  /** Rohtext des letzten Listenpunkts (Folgezeilen werden angehängt). */
  let itemText: string[] = [];

  const flushItem = () => {
    if (list && itemText.length > 0) {
      const item = list.items[list.items.length - 1];
      item.inlines = parseInline(itemText.join('\n'));
      itemText = [];
    }
  };
  const flush = () => {
    if (paragraph.length > 0) {
      const inlines = parseInline(paragraph.join('\n'));
      if (inlines.length > 0) blocks.push({ kind: 'paragraph', inlines });
      paragraph = [];
    }
    if (quote.length > 0) {
      const inlines = parseInline(quote.join('\n'));
      if (inlines.length > 0) blocks.push({ kind: 'quote', inlines });
      quote = [];
    }
    if (list) {
      flushItem();
      list.items = list.items.filter((item) => item.inlines.length > 0);
      if (list.items.length > 0) blocks.push(list);
      list = null;
    }
  };

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];

    const fence = FENCE.exec(line);
    if (fence) {
      flush();
      const marker = fence[1];
      const body: string[] = [];
      i++;
      while (i < lines.length && !(lines[i].trim().startsWith(marker[0].repeat(3)) && lines[i].trim().replace(/[`~]/g, '') === '')) {
        body.push(lines[i]);
        i++;
      }
      const text = body.join('\n').replace(/\s+$/, '');
      if (text) blocks.push({ kind: 'code', text });
      continue;
    }

    if (line.trim() === '') {
      // Eine Leerzeile beendet Absatz und Zitat; eine Liste darf Leerzeilen zwischen ihren Punkten haben.
      if (paragraph.length > 0 || quote.length > 0) flush();
      else flushItem();
      continue;
    }
    if (FULL_CHANGELOG.test(line) || TABLE_RULE.test(line)) continue;

    const heading = HEADING.exec(line);
    if (heading) {
      flush();
      const inlines = parseInline(heading[2]);
      if (inlines.length > 0) blocks.push({ kind: 'heading', level: Math.min(3, heading[1].length) as 1 | 2 | 3, inlines });
      continue;
    }
    if (RULE.test(line)) {
      flush();
      blocks.push({ kind: 'rule' });
      continue;
    }

    const item = ITEM.exec(line);
    if (item) {
      const ordered = item[2] !== undefined;
      const depth = indentDepth(item[1]);
      if (paragraph.length > 0 || quote.length > 0 || (list && depth === 0 && list.ordered !== ordered)) flush();
      flushItem();
      if (!list) list = { kind: 'list', ordered, items: [] };
      // Aufgabenlisten: „[x]“ wird zu einem Häkchen.
      const text = item[3].replace(/^\[ \]\s+/, '☐ ').replace(/^\[[xX]\]\s+/, '☑ ');
      list.items.push({ depth, inlines: [] });
      itemText = [text];
      continue;
    }
    // Eingerückte Folgezeile eines Listenpunkts.
    if (list && itemText.length > 0 && /^\s+\S/.test(line)) {
      itemText.push(line.trim());
      continue;
    }

    const quoted = QUOTE.exec(line);
    if (quoted) {
      if (paragraph.length > 0 || list) flush();
      quote.push(quoted[1]);
      continue;
    }

    if (list || quote.length > 0) flush();
    paragraph.push(line.includes('|') && /^\s*\|.*\|\s*$/.test(line) ? tableRow(line) : line.trim());
  }
  flush();
  // Eine Trennlinie am Anfang oder Ende trennt nichts.
  while (blocks[0]?.kind === 'rule') blocks.shift();
  while (blocks[blocks.length - 1]?.kind === 'rule') blocks.pop();
  return blocks;
}

/** Ist `tag` dieselbe Version wie die installierte? (Vergleich ohne führendes „v“ und ohne Groß-/Kleinschreibung.) */
export function sameVersionTag(a: string | null | undefined, b: string | null | undefined): boolean {
  if (!a || !b) return false;
  const norm = (tag: string) => tag.trim().toLowerCase().replace(/^v(?=\d)/, '');
  return norm(a) === norm(b);
}
