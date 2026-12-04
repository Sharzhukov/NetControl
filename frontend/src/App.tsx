import React from 'react';
import { api } from './api';
import { AppContext, latencyFromQuality, qualityFromLatency } from './state';
import { NavIcon, ThemeIcon } from './ui';
import { About } from './pages/About';
import { Apps } from './pages/Apps';
import { Home } from './pages/Home';
import { Profiles } from './pages/Profiles';
import { Settings } from './pages/Settings';
import type { Language, Page, Profile, Snapshot, Theme } from './types';

const NAV: { id: Page; ru: string; en: string }[] = [
  { id: 'home', ru: 'Обзор', en: 'Overview' },
  { id: 'apps', ru: 'Приложения', en: 'Applications' },
  { id: 'profiles', ru: 'Профили', en: 'Profiles' },
  { id: 'settings', ru: 'Настройки', en: 'Settings' },
  { id: 'about', ru: 'О проекте', en: 'About' },
];

const PAGE_IDS: Page[] = NAV.map(item => item.id);

/** The current page is kept in the URL hash, so navigation survives a reload. */
function pageFromHash(): Page {
  const value = window.location.hash.replace(/^#\/?/, '') as Page;
  return PAGE_IDS.includes(value) ? value : 'home';
}

export function App() {
  const [language, setLanguage] = React.useState<Language>(() =>
    localStorage.getItem('netcontrol-language') === 'en' ? 'en' : 'ru',
  );
  const [theme, setTheme] = React.useState<Theme>(() =>
    localStorage.getItem('netcontrol-theme') === 'dark' ? 'dark' : 'light',
  );
  const [snapshot, setSnapshot] = React.useState<Snapshot | null>(null);
  const [draft, setDraft] = React.useState<Profile | null>(null);
  const [quality, setQualityState] = React.useState(100);
  const [page, setPage] = React.useState<Page>(pageFromHash);
  const [busy, setBusy] = React.useState(false);
  const [error, setError] = React.useState('');
  const [notice, setNotice] = React.useState('');

  const t = React.useCallback(
    (ru: string, en: string) => (language === 'ru' ? ru : en),
    [language],
  );

  const applySnapshot = React.useCallback((next: Snapshot) => {
    setSnapshot(next);
    const selected =
      next.settings.profiles.find(profile => profile.name === next.settings.active_profile) ??
      next.settings.profiles[0] ??
      null;
    setDraft(selected ? { ...selected } : null);
    setQualityState(selected ? qualityFromLatency(selected.latency_ms) : 100);
  }, []);

  const reload = React.useCallback(async () => {
    applySnapshot(await api.snapshot());
  }, [applySnapshot]);

  const run = React.useCallback(
    async <T,>(action: () => Promise<T>, success?: string) => {
      setBusy(true);
      setError('');
      setNotice('');
      try {
        const result = await action();
        if (success) setNotice(success);
        if (result && typeof result === 'object' && 'settings' in (result as object)) {
          applySnapshot(result as unknown as Snapshot);
        } else {
          applySnapshot(await api.snapshot());
        }
      } catch (reason) {
        setError(String(reason));
      } finally {
        setBusy(false);
      }
    },
    [applySnapshot],
  );

  const setQuality = React.useCallback((value: number) => {
    const clamped = Math.max(0, Math.min(100, value));
    setQualityState(clamped);
    setDraft(current =>
      current ? { ...current, latency_ms: latencyFromQuality(clamped) } : current,
    );
  }, []);

  React.useEffect(() => {
    reload().catch(reason =>
      setError(
        `${language === 'ru' ? 'Не удалось загрузить NetControl' : 'Could not load NetControl'}: ${String(reason)}`,
      ),
    );
    // Load once: switching language must not discard an unsaved draft.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [reload]);

  React.useEffect(() => {
    localStorage.setItem('netcontrol-language', language);
    document.documentElement.lang = language;
  }, [language]);

  React.useEffect(() => {
    localStorage.setItem('netcontrol-theme', theme);
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  // While something is running, refresh the counters twice a second so the
  // overview looks alive. The draft is left alone: a background refresh must
  // never discard unsaved slider changes.
  const shaperRunning = snapshot?.shaper.running ?? false;
  const proxyRunning = snapshot?.running ?? false;
  React.useEffect(() => {
    if (!shaperRunning && !proxyRunning) return;
    const timer = window.setInterval(() => {
      api
        .snapshot()
        .then(next => setSnapshot(next))
        .catch(() => {});
    }, 500);
    return () => window.clearInterval(timer);
  }, [shaperRunning, proxyRunning]);

  const active = Boolean(proxyRunning || shaperRunning);
  const currentPage = NAV.find(item => item.id === page);

  // Navigation is mirrored into the URL hash so the window remembers the page
  // after a reload and the browser back button works inside the shell.
  React.useEffect(() => {
    const onHashChange = () => setPage(pageFromHash());
    window.addEventListener('hashchange', onHashChange);
    return () => window.removeEventListener('hashchange', onHashChange);
  }, []);

  const navigate = React.useCallback((next: Page) => {
    if (window.location.hash === `#/${next}`) {
      setPage(next);
      return;
    }
    window.location.hash = `#/${next}`;
  }, []);

  const contextValue = React.useMemo(
    () => ({
      snapshot,
      draft,
      setDraft,
      quality,
      setQuality,
      language,
      t,
      busy,
      error,
      notice,
      setError,
      setNotice,
      run,
      reload,
    }),
    [snapshot, draft, quality, setQuality, language, t, busy, error, notice, run, reload],
  );

  return (
    <AppContext.Provider value={contextValue}>
      <div className="shell" data-theme={theme}>
        <aside className="sidebar">
          <div className="brand">
            <span className="brand-mark">
              <svg viewBox="0 0 48 48" aria-hidden="true">
                <path d="M10 35V13l28 22V13" />
                <circle cx="10" cy="13" r="3" />
                <circle cx="38" cy="35" r="3" />
              </svg>
            </span>
            <div>
              <b>NetControl</b>
              <small>NETWORK LAB</small>
            </div>
          </div>

          <div className="nav-caption">{t('РАБОЧЕЕ ПРОСТРАНСТВО', 'WORKSPACE')}</div>
          <nav className="nav">
            {NAV.map(item => (
              <button
                key={item.id}
                className={`nav-item ${page === item.id ? 'active' : ''}`}
                onClick={() => navigate(item.id)}
              >
                <NavIcon name={item.id} />
                {t(item.ru, item.en)}
              </button>
            ))}
          </nav>

          <div className="sidebar-footer">
            <div className="side-status">
              <i className={`dot ${active ? 'live' : ''}`} />
              <span>
                {shaperRunning
                  ? t('Перехват работает', 'Interception running')
                  : proxyRunning
                    ? t('Прокси работает', 'Proxy running')
                    : t('Всё остановлено', 'Everything stopped')}
              </span>
            </div>
            <small>{t('Версия 0.1.0 · MVP', 'Version 0.1.0 · MVP')}</small>
          </div>
        </aside>

        <main className="main">
          <header className="topbar">
            <div className="topbar-title">
              NetControl <span aria-hidden="true">/</span>{' '}
              <b>{currentPage ? t(currentPage.ru, currentPage.en) : ''}</b>
            </div>
            <div className="topbar-actions">
              <span className="platform-chip">
                {snapshot?.platform.platform ?? t('Подключение…', 'Connecting…')}
              </span>
              <span className={`status-pill ${active ? 'running' : ''}`}>
                <i className="dot" />
                <span>{active ? t('АКТИВЕН', 'ACTIVE') : t('ГОТОВ', 'READY')}</span>
              </span>
              <button
                className="icon-btn"
                onClick={() => setTheme(theme === 'light' ? 'dark' : 'light')}
                aria-label={
                  theme === 'light'
                    ? t('Включить тёмную тему', 'Switch to dark theme')
                    : t('Включить светлую тему', 'Switch to light theme')
                }
                title={t('Сменить тему', 'Toggle theme')}
              >
                {<ThemeIcon dark={theme === 'dark'} />}
              </button>
              <button
                className="icon-btn"
                onClick={() => setLanguage(language === 'ru' ? 'en' : 'ru')}
                aria-label={t('Switch language to English', 'Переключить язык на русский')}
                title={t('Сменить язык', 'Toggle language')}
              >
                {language === 'ru' ? 'EN' : 'RU'}
              </button>
            </div>
          </header>

          <div className="content">
            {snapshot?.configError && (
              <div className="message error">
                <span>
                  {t('Файл настроек повреждён:', 'The configuration file is invalid:')}{' '}
                  {snapshot.configError}
                </span>
                <button
                  className="btn sm secondary"
                  disabled={busy}
                  onClick={() =>
                    void run(
                      () => api.resetConfig(),
                      t(
                        'Настройки сброшены, старая копия сохранена',
                        'Settings reset; the old file was backed up',
                      ),
                    )
                  }
                >
                  {t('Сбросить настройки', 'Reset settings')}
                </button>
              </div>
            )}
            {error && <div className="message error">{error}</div>}
            {notice && <div className="message notice">{notice}</div>}

            {page === 'home' && <Home go={setPage} />}
            {page === 'apps' && <Apps />}
            {page === 'profiles' && <Profiles />}
            {page === 'settings' && <Settings />}
            {page === 'about' && <About />}

            <footer>
              <span>NetControl · Apache-2.0</span>
              <span>
                {t(
                  'Локальный режим · управление через Tauri IPC',
                  'Local mode · managed through Tauri IPC',
                )}
              </span>
            </footer>
          </div>
        </main>
      </div>
    </AppContext.Provider>
  );
}
