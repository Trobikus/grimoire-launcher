import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from 'react';
import './auth.css';
import { api, errorMessage } from './api';
import type { AuthStatus } from './types';
import { UpdateBanner } from './components/UpdateBanner';

/** Wie oft die Anmeldung im Hintergrund geprüft wird (erneuert das Zugriffstoken, bemerkt widerrufene Anmeldungen). */
const RECHECK_MS = 15 * 60 * 1000;

type SignedIn = Extract<AuthStatus, { state: 'signedIn' }>;
interface AuthContextValue {
  account: SignedIn;
  logout: () => Promise<void>;
}
const AuthContext = createContext<AuthContextValue | null>(null);

export function useAuth(): AuthContextValue {
  const value = useContext(AuthContext);
  if (!value) throw new Error('useAuth außerhalb von <AuthGate>');
  return value;
}

type Phase = { kind: 'loading' } | { kind: 'failed'; message: string } | { kind: 'ready'; status: AuthStatus };

/**
 * Sperre vor der gesamten Oberfläche: Solange niemand mit dem Grimoire-Konto angemeldet ist, wird weder die Bibliothek noch
 * der Store geladen oder angezeigt. (Das ist Bedienführung, kein Kopierschutz; siehe docs/LAUNCHER_LOGIN.md.)
 */
export function AuthGate({ children }: { children: ReactNode }) {
  const [phase, setPhase] = useState<Phase>({ kind: 'loading' });

  const check = useCallback(async () => {
    try {
      setPhase({ kind: 'ready', status: await api.authStatus() });
    } catch (err) {
      // Beim ersten Start sichtbar machen; bei der Hintergrundprüfung den bisherigen Zustand nicht zerstören.
      setPhase((prev) => (prev.kind === 'ready' ? prev : { kind: 'failed', message: errorMessage(err) }));
    }
  }, []);

  useEffect(() => {
    void check();
    const timer = window.setInterval(() => void check(), RECHECK_MS);
    return () => window.clearInterval(timer);
  }, [check]);

  const logout = useCallback(async () => {
    await api.authLogout();
    setPhase({ kind: 'ready', status: { state: 'signedOut' } });
  }, []);

  if (phase.kind === 'ready' && phase.status.state === 'signedIn') {
    return <AuthContext.Provider value={{ account: phase.status, logout }}>{children}</AuthContext.Provider>;
  }
  if (phase.kind === 'loading') {
    return (
      <div className="gate" role="status" aria-live="polite">
        <img className="gate__mark" src="/favicon.svg" alt="" width={64} height={64} />
        <p className="gate__muted">Anmeldung wird geprüft…</p>
      </div>
    );
  }
  return (
    <LoginScreen
      initialError={phase.kind === 'failed' ? `Der Anmeldestatus konnte nicht geprüft werden: ${phase.message}` : null}
      reason={phase.kind === 'ready' && phase.status.state === 'signedOut' ? (phase.status.reason ?? null) : null}
      onSignedIn={(status) => setPhase({ kind: 'ready', status })}
    />
  );
}

const REASONS: Record<'expired' | 'offlineExpired', string> = {
  expired: 'Deine Anmeldung ist abgelaufen oder wurde beendet. Bitte melde dich neu an.',
  offlineExpired: 'Der Launcher war zu lange offline, um deine Anmeldung zu bestätigen. Bitte verbinde dich mit dem Internet und melde dich an.',
};

function LoginScreen({
  initialError,
  reason,
  onSignedIn,
}: {
  initialError: string | null;
  reason: 'expired' | 'offlineExpired' | null;
  onSignedIn: (status: AuthStatus) => void;
}) {
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState<string | null>(initialError);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const start = async () => {
    setError(null);
    setWaiting(true);
    try {
      const status = await api.authLogin();
      if (mounted.current) onSignedIn(status);
    } catch (err) {
      if (mounted.current) setError(errorMessage(err));
    } finally {
      if (mounted.current) setWaiting(false);
    }
  };

  return (
    <div className="gate">
      <main className="gate__card" aria-labelledby="gate-title">
        <img className="gate__mark" src="/favicon.svg" alt="" width={64} height={64} />
        <h1 id="gate-title" className="gate__title">
          Willkommen im Grimoire Launcher
        </h1>
        <p className="gate__lede">Melde dich mit deinem Grimoire-Konto an, um deine Bibliothek zu öffnen.</p>

        {reason && !error && (
          <p className="gate__notice" role="status">
            {REASONS[reason]}
          </p>
        )}
        {error && (
          <p className="gate__error" role="alert">
            {error}
          </p>
        )}

        {waiting ? (
          <>
            <p className="gate__muted" role="status" aria-live="polite">
              Warte auf die Anmeldung im Browser…
            </p>
            <button type="button" className="btn" onClick={() => void api.authCancelLogin()}>
              Abbrechen
            </button>
          </>
        ) : (
          <button type="button" className="btn btn--primary" onClick={() => void start()} autoFocus>
            Mit Grimoire-Konto anmelden
          </button>
        )}
        <p className="gate__hint">
          Die Anmeldung öffnet sich in deinem Browser. Dein Passwort gibst du nur dort ein; der Launcher sieht es nie. Noch kein Konto? Du
          kannst es auf der Anmeldeseite anlegen.
        </p>
      </main>
      <UpdateBanner blocked={waiting} />
    </div>
  );
}
