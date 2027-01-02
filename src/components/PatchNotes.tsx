import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { api, errorMessage } from '../api';
import { formatDate } from '../format';
import { parsePatchNotes, sameVersionTag, type Block, type Inline } from '../patchNotes';
import type { ReleaseNote, RepoLink } from '../types';
import { isNewerVersion } from '../version';
import './PatchNotes.css';

interface PatchNotesProps {
  repo: RepoLink;
  /** Installierte Version (null = nicht installiert). */
  installedTag: string | null;
}

type Load = { status: 'loading' } | { status: 'error'; message: string } | { status: 'ready'; notes: ReleaseNote[] };

/** So viele Versionen stehen sofort da; ältere kommen auf Knopfdruck dazu. */
const VISIBLE_AT_FIRST = 3;

function Inlines({ inlines }: { inlines: Inline[] }) {
  return (
    <>
      {inlines.map((inline, index) => {
        let node: ReactNode = inline.text;
        if (inline.code) node = <code>{node}</code>;
        if (inline.italic) node = <em>{node}</em>;
        if (inline.bold) node = <strong>{node}</strong>;
        return <span key={index}>{node}</span>;
      })}
    </>
  );
}

function Blocks({ blocks }: { blocks: Block[] }) {
  return (
    <>
      {blocks.map((block, index) => {
        switch (block.kind) {
          case 'heading':
            return (
              <p key={index} className={`notes__h notes__h--${block.level}`} role="heading" aria-level={block.level + 3}>
                <Inlines inlines={block.inlines} />
              </p>
            );
          case 'paragraph':
            return (
              <p key={index} className="notes__p">
                <Inlines inlines={block.inlines} />
              </p>
            );
          case 'quote':
            return (
              <blockquote key={index} className="notes__quote">
                <Inlines inlines={block.inlines} />
              </blockquote>
            );
          case 'list': {
            const List = block.ordered ? 'ol' : 'ul';
            return (
              <List key={index} className="notes__list">
                {block.items.map((item, itemIndex) => (
                  <li key={itemIndex} className={item.depth > 0 ? `notes__li notes__li--d${item.depth}` : 'notes__li'}>
                    <Inlines inlines={item.inlines} />
                  </li>
                ))}
              </List>
            );
          }
          case 'code':
            return (
              <pre key={index} className="notes__code">
                <code>{block.text}</code>
              </pre>
            );
          case 'rule':
            return <hr key={index} className="notes__rule" />;
        }
      })}
    </>
  );
}

function NoteEntry({ note, installedTag, open, onToggle }: { note: ReleaseNote; installedTag: string | null; open: boolean; onToggle: () => void }) {
  const blocks = useMemo(() => parsePatchNotes(note.body), [note.body]);
  const isInstalled = sameVersionTag(note.tag, installedTag);
  const isNew = !isInstalled && Boolean(installedTag) && isNewerVersion(note.tag, installedTag);
  // Ein Titel, der nur die Version wiederholt, sagt nichts Neues.
  const title = note.name && !sameVersionTag(note.name, note.tag) ? note.name : null;
  const bodyId = `notes-${note.tag.replace(/[^A-Za-z0-9_-]/g, '-')}`;
  return (
    <li className={`notes__entry${open ? ' notes__entry--open' : ''}`}>
      <button type="button" className="notes__head" aria-expanded={open} aria-controls={bodyId} onClick={onToggle}>
        <span className="notes__chevron" aria-hidden="true" />
        <span className="notes__tag">{note.tag}</span>
        {title && <span className="notes__name">{title}</span>}
        {isInstalled && <span className="notes__badge notes__badge--installed">Installiert</span>}
        {isNew && <span className="notes__badge notes__badge--new">Neu</span>}
        <span className="notes__date">{note.publishedAt ? formatDate(note.publishedAt) : ''}</span>
      </button>
      {open && (
        <div className="notes__body" id={bodyId}>
          {blocks.length > 0 ? <Blocks blocks={blocks} /> : <p className="notes__none">Zu dieser Version gibt es keine Patchnotizen.</p>}
          {note.truncated && <p className="notes__none">Der Text ist sehr lang und wurde hier gekürzt.</p>}
        </div>
      )}
    </li>
  );
}

/** Patchnotizen eines Spiels: die neuesten Versionen mit dem Text ihrer Releases. */
export function PatchNotes({ repo, installedTag }: PatchNotesProps) {
  const [load, setLoad] = useState<Load>({ status: 'loading' });
  const [attempt, setAttempt] = useState(0);
  /** Vom Nutzer auf- oder zugeklappte Versionen (sonst: nur die neueste ist offen). */
  const [toggled, setToggled] = useState<Record<string, boolean>>({});
  const [showAll, setShowAll] = useState(false);

  // Neu laden, wenn sich die installierte Version ändert: Nach einem Update gibt es meist eine neue Notiz.
  useEffect(() => {
    let disposed = false;
    setLoad((current) => (current.status === 'ready' ? current : { status: 'loading' }));
    api
      .fetchReleaseNotes(repo.owner, repo.name)
      .then((notes) => !disposed && setLoad({ status: 'ready', notes }))
      .catch((err) => {
        if (disposed) return;
        // Eine schon gezeigte Liste bleibt stehen; nur ohne Liste wird der Fehler zur Anzeige.
        setLoad((current) => (current.status === 'ready' ? current : { status: 'error', message: errorMessage(err) }));
      });
    return () => {
      disposed = true;
    };
  }, [repo.owner, repo.name, installedTag, attempt]);

  return (
    <section className="notes" aria-labelledby="notes-title">
      <h3 className="detail__section" id="notes-title">
        Patchnotizen
      </h3>
      {load.status === 'loading' && (
        <p className="muted" role="status">
          Patchnotizen werden geladen…
        </p>
      )}
      {load.status === 'error' && (
        <div className="notes__empty" role="alert">
          <p className="notes__empty-title">Die Patchnotizen konnten nicht geladen werden.</p>
          <p className="notes__empty-text">{load.message}</p>
          <button
            type="button"
            className="btn btn--ghost"
            onClick={() => {
              setLoad({ status: 'loading' });
              setAttempt((n) => n + 1);
            }}
          >
            Erneut versuchen
          </button>
        </div>
      )}
      {load.status === 'ready' && load.notes.length === 0 && (
        <div className="notes__empty">
          <p className="notes__empty-title">Noch keine Patchnotizen</p>
          <p className="notes__empty-text">Sobald für dieses Spiel eine Version mit Notizen veröffentlicht wird, stehen sie hier.</p>
        </div>
      )}
      {load.status === 'ready' && load.notes.length > 0 && (
        <>
          <ul className="notes__entries">
            {(showAll ? load.notes : load.notes.slice(0, VISIBLE_AT_FIRST)).map((note, index) => (
              <NoteEntry
                key={note.tag}
                note={note}
                installedTag={installedTag}
                open={toggled[note.tag] ?? index === 0}
                onToggle={() => setToggled((prev) => ({ ...prev, [note.tag]: !(prev[note.tag] ?? index === 0) }))}
              />
            ))}
          </ul>
          {!showAll && load.notes.length > VISIBLE_AT_FIRST && (
            <button type="button" className="dlbox__link notes__more" onClick={() => setShowAll(true)}>
              {load.notes.length - VISIBLE_AT_FIRST === 1 ? '1 ältere Version anzeigen' : `${load.notes.length - VISIBLE_AT_FIRST} ältere Versionen anzeigen`}
            </button>
          )}
        </>
      )}
    </section>
  );
}
