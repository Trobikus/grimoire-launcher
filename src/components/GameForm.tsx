import { useRef, useState } from 'react';
import { useFocusTrap } from '../hooks/useFocusTrap';
import { convertFileSrc } from '@tauri-apps/api/core';
import type { Game, GameInput, RepoLink } from '../types';
import { api, errorMessage } from '../api';
import { parentDir, titleFromPath } from '../format';

interface GameFormProps {
  /** Vorhandenes Spiel im Bearbeitungsmodus, sonst `null` (neues Spiel). */
  game: Game | null;
  onSave: (input: GameInput) => Promise<void>;
  onClose: () => void;
}

type Source = 'local' | 'github';

export function GameForm({ game, onSave, onClose }: GameFormProps) {
  const dialogRef = useRef<HTMLDivElement>(null);
  useFocusTrap(dialogRef);
  const [title, setTitle] = useState(game?.title ?? '');
  const [exePath, setExePath] = useState(game?.exePath ?? '');
  const [args, setArgs] = useState(game?.args ?? '');
  const [workingDir, setWorkingDir] = useState(game?.workingDir ?? '');
  const [description, setDescription] = useState(game?.description ?? '');
  const [coverPath, setCoverPath] = useState<string | null>(game?.coverPath ?? null);
  const [source, setSource] = useState<Source>(game?.repo ? 'github' : 'local');
  const [repoOwner, setRepoOwner] = useState(game?.repo?.owner ?? '');
  const [repoName, setRepoName] = useState(game?.repo?.name ?? '');
  const [assetPattern, setAssetPattern] = useState(game?.repo?.assetPattern ?? '');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const pickExe = async () => {
    try {
      const picked = await api.pickExecutable();
      if (!picked) return;
      setExePath(picked);
      if (!title.trim()) setTitle(titleFromPath(picked));
      if (!workingDir.trim()) setWorkingDir(parentDir(picked));
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const pickCover = async () => {
    try {
      const picked = await api.pickImage();
      if (!picked) return;
      setBusy(true);
      setCoverPath(await api.importCover(picked));
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  const repoValid = repoOwner.trim().length > 0 && repoName.trim().length > 0;
  const localValid = exePath.trim().length > 0;
  const canSubmit = title.trim().length > 0 && (source === 'github' ? repoValid : localValid) && !busy;

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setBusy(true);
    try {
      const repo: RepoLink | null =
        source === 'github'
          ? {
              owner: repoOwner.trim(),
              name: repoName.trim(),
              assetPattern: assetPattern.trim() ? assetPattern.trim() : null,
            }
          : null;
      await onSave({
        title: title.trim(),
        exePath: source === 'github' ? '' : exePath.trim(),
        args: source === 'github' ? '' : args,
        workingDir: source === 'github' || !workingDir.trim() ? null : workingDir.trim(),
        description,
        coverPath,
        repo,
      });
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="modal" ref={dialogRef} role="dialog" aria-modal="true" aria-label={game ? 'Spiel bearbeiten' : 'Spiel hinzufügen'} onKeyDown={(e) => e.key === 'Escape' && onClose()}>
      <form className="modal__panel" onSubmit={submit}>
        <header className="modal__head">
          <h2>{game ? 'Spiel bearbeiten' : 'Spiel hinzufügen'}</h2>
          <button type="button" className="modal__close" onClick={onClose} aria-label="Schließen">
            ×
          </button>
        </header>

        <div className="modal__body">
          <div className="field field--cover">
            <div className={`field__preview${coverPath ? '' : ' field__preview--empty'}`}>
              {coverPath ? <img src={convertFileSrc(coverPath)} alt="" /> : <span>Deckbild</span>}
            </div>
            <div className="field__coverbuttons">
              <button type="button" className="btn" onClick={pickCover} disabled={busy}>
                Bild wählen…
              </button>
              {coverPath && (
                <button type="button" className="btn btn--ghost" onClick={() => setCoverPath(null)}>
                  Entfernen
                </button>
              )}
              <p className="muted">PNG, JPG oder WebP – hochkant wirkt am besten.</p>
            </div>
          </div>

          <label className="field">
            <span className="field__label">Titel *</span>
            <input className="input" value={title} onChange={(e) => setTitle(e.target.value)} autoFocus required maxLength={120} />
          </label>

          <div className="field">
            <span className="field__label">Quelle</span>
            <div className="segmented" role="tablist">
              <button
                type="button"
                role="tab"
                aria-selected={source === 'local'}
                className={`segmented__option${source === 'local' ? ' segmented__option--active' : ''}`}
                onClick={() => setSource('local')}
              >
                Lokale Datei
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={source === 'github'}
                className={`segmented__option${source === 'github' ? ' segmented__option--active' : ''}`}
                onClick={() => setSource('github')}
              >
                GitHub-Repo
              </button>
            </div>
            {source === 'github' && (
              <p className="muted field__hint">
                Der Launcher lädt automatisch das neueste Release passend zum Betriebssystem herunter.
              </p>
            )}
          </div>

          {source === 'github' ? (
            <>
              <div className="field field--two">
                <label className="field">
                  <span className="field__label">Eigentümer *</span>
                  <input
                    className="input"
                    value={repoOwner}
                    onChange={(e) => setRepoOwner(e.target.value)}
                    placeholder="grimoire-interactive"
                    required
                  />
                </label>
                <label className="field">
                  <span className="field__label">Repo-Name *</span>
                  <input
                    className="input"
                    value={repoName}
                    onChange={(e) => {
                      setRepoName(e.target.value);
                      if (!title.trim()) setTitle(titleFromPath(e.target.value));
                    }}
                    placeholder="nebelburg"
                    required
                  />
                </label>
              </div>
              <label className="field">
                <span className="field__label">Asset-Muster (optional)</span>
                <input
                  className="input"
                  value={assetPattern}
                  onChange={(e) => setAssetPattern(e.target.value)}
                  placeholder="z. B. portable – nur nötig, wenn der Dateiname das OS nicht verrät"
                />
                <p className="muted field__hint">
                  Benenne deine Release-Dateien nach dem Muster <code>spiel-v1.2.0-windows-x64.zip</code> (bzw.{' '}
                  <code>-linux-x64</code>/<code>-macos-aarch64</code>) – dann wählt der Launcher automatisch die richtige.
                </p>
              </label>
            </>
          ) : (
            <>
              <div className="field">
                <span className="field__label">Programmdatei (.exe) *</span>
                <div className="field__row">
                  <input className="input" value={exePath} onChange={(e) => setExePath(e.target.value)} required placeholder="C:\Spiele\MeinSpiel\MeinSpiel.exe" />
                  <button type="button" className="btn" onClick={pickExe} disabled={busy}>
                    Durchsuchen…
                  </button>
                </div>
              </div>

              <label className="field">
                <span className="field__label">Arbeitsverzeichnis</span>
                <input className="input" value={workingDir} onChange={(e) => setWorkingDir(e.target.value)} placeholder="Standard: Ordner der Programmdatei" />
              </label>

              <label className="field">
                <span className="field__label">Startargumente</span>
                <input className="input" value={args} onChange={(e) => setArgs(e.target.value)} placeholder="-windowed -screen-fullscreen 0" />
              </label>
            </>
          )}

          <label className="field">
            <span className="field__label">Beschreibung</span>
            <textarea className="input input--area" value={description} onChange={(e) => setDescription(e.target.value)} rows={3} maxLength={600} />
          </label>

          {error && <div className="alert" role="alert">{error}</div>}
        </div>

        <footer className="modal__foot">
          <button type="button" className="btn btn--ghost" onClick={onClose}>
            Abbrechen
          </button>
          <button type="submit" className="btn btn--primary" disabled={!canSubmit}>
            {busy ? 'Speichern…' : game ? 'Änderungen speichern' : 'Zur Bibliothek hinzufügen'}
          </button>
        </footer>
      </form>
    </div>
  );
}
