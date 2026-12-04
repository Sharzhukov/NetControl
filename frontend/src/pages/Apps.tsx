import React from 'react';
import { api } from '../api';
import { findRule, groupProcesses, normalizeApp, useApp } from '../state';
import { Badge, Empty, PageHeader } from '../ui';
import type { ProcessInfo } from '../types';

const SYSTEM_PATHS = [/^c:\/windows\/system32/i, /^c:\/windows\/syswow64/i, /^\/usr\/libexec\//i, /^\/usr\/sbin\//i, /^\/sbin\//i, /^\/system\//i, /^\/library\/apple\//i];
const SYSTEM_NAMES = /^(system|registry|memory compression|svchost\.exe|csrss\.exe|services\.exe|lsass\.exe|smss\.exe|wininit\.exe|winlogon\.exe|dwm\.exe|fontdrvhost\.exe|spoolsv\.exe|taskhostw\.exe|sihost\.exe|ctfmon\.exe|searchindexer\.exe|securityhealthservice\.exe|msmpeng\.exe|kernel_task|launchd|windowserver|logd|mds|mdworker|systemd|kworker.*)$/i;

function isSystemProcess(process: ProcessInfo): boolean {
  const path = (process.executable_path ?? '').toLowerCase().replace(/\\/g, '/');
  return SYSTEM_PATHS.some(pattern => pattern.test(path)) || SYSTEM_NAMES.test(process.name);
}

export function Apps() {
  const { snapshot, run, busy, t, setError } = useApp();
  const [processes, setProcesses] = React.useState<ProcessInfo[]>([]);
  const [loaded, setLoaded] = React.useState(false);
  const [query, setQuery] = React.useState('');
  const [showSystem, setShowSystem] = React.useState(true);
  const [manual, setManual] = React.useState('');
  const [manualAction, setManualAction] = React.useState('block');

  const load = React.useCallback(async () => {
    try {
      const result = await api.processes();
      setProcesses(result.processes);
      setLoaded(true);
    } catch (reason) {
      setError(String(reason));
    }
  }, [setError]);

  React.useEffect(() => {
    void load();
  }, [load]);

  const shaper = snapshot?.shaper;
  const rules = snapshot?.settings.rules ?? [];
  const profiles = snapshot?.settings.profiles ?? [];
  const ready = Boolean(shaper?.supported && shaper.driver_found && shaper.elevated);
  const running = Boolean(shaper?.running);

  const visible = React.useMemo(() => {
    const needle = query.trim().toLowerCase();
    return processes.filter(
      process =>
        (showSystem || !isSystemProcess(process)) &&
        `${process.name} ${process.pid} ${process.executable_path ?? ''}`
          .toLowerCase()
          .includes(needle),
    );
  }, [processes, query, showSystem]);

  const groups = React.useMemo(() => groupProcesses(visible), [visible]);

  function valueFor(key: string): string {
    const rule = findRule(rules, key);
    if (!rule) return '';
    return rule.action === 'shape' ? `shape:${rule.profile}` : rule.action;
  }

  async function assign(key: string, value: string) {
    const app = key.trim();
    if (!app) return;
    if (!value) {
      const matched = findRule(rules, app);
      if (matched && normalizeApp(matched.app) !== normalizeApp(app)) {
        // The application is covered by a wildcard rule: an explicit bypass
        // keeps it out of the way without deleting the wildcard.
        await run(
          () => api.upsertRule({ app, action: 'bypass', profile: '', enabled: true }),
          t(`${app} исключён из обработки`, `${app} excluded from shaping`),
        );
        return;
      }
      await run(() => api.deleteRule(app), t('Правило удалено', 'Rule removed'));
      return;
    }
    if (value === 'block') {
      await run(
        () => api.upsertRule({ app, action: 'block', profile: '', enabled: true }),
        t('Приложение заблокировано', 'Application blocked'),
      );
      return;
    }
    if (value === 'bypass') {
      await run(
        () => api.upsertRule({ app, action: 'bypass', profile: '', enabled: true }),
        t('Приложение исключено из обработки', 'Application excluded from shaping'),
      );
      return;
    }
    const profile = value.slice('shape:'.length);
    await run(
      () => api.upsertRule({ app, action: 'shape', profile, enabled: true }),
      t(`Профиль «${profile}» применён к ${app}`, `Profile "${profile}" applied to ${app}`),
    );
  }

  return (
    <>
      <PageHeader
        eyebrow={t('УПРАВЛЕНИЕ ПО ПРИЛОЖЕНИЯМ', 'PER-APPLICATION CONTROL')}
        title={t('Приложения', 'Applications')}
        description={t(
          'Выберите программу и профиль: её трафик будет замедлен, остальной — нет.',
          'Pick a program and a profile: its traffic is shaped, everything else is untouched.',
        )}
        actions={
          <button className="btn secondary" disabled={busy} onClick={() => void load()}>
            {t('Обновить список', 'Refresh list')}
          </button>
        }
      />

      <section className={`card ${running ? 'card-live' : ''}`}>
        <div className="card-head">
          <div>
            <p className="eyebrow">{t('РЕЖИМ ПЕРЕХВАТА', 'INTERCEPTION MODE')}</p>
            <h2 className="card-title">{t('Перехват по приложениям', 'Per-application interception')}</h2>
            <p className="card-sub">
              {shaper ? t(shaper.message, shaper.message_en) : t('Проверка…', 'Checking…')}
            </p>
          </div>
          {running ? (
            <Badge tone="good">{t('РАБОТАЕТ', 'RUNNING')}</Badge>
          ) : shaper?.supported ? (
            <Badge tone={ready ? 'warn' : 'bad'}>
              {ready ? t('ГОТОВ', 'READY') : t('НУЖНЫ ПРАВА', 'NEEDS ADMIN')}
            </Badge>
          ) : (
            <Badge tone="bad">{t('НЕДОСТУПЕН', 'UNAVAILABLE')}</Badge>
          )}
        </div>

        {shaper?.supported && !shaper.elevated && (
          <div className="banner warn">
            <b>{t('Приложение запущено без прав администратора', 'The app is not elevated')}</b>
            <span>
              {t(
                'WinDivert требует администратора. Перезапустите NetControl с повышенными правами, чтобы включить перехват.',
                'WinDivert requires administrator rights. Relaunch NetControl elevated to enable interception.',
              )}
            </span>
          </div>
        )}

        {running && (
          <div className="stat-grid">
            <div className="stat">
              <span>{t('Обработано', 'Inspected')}</span>
              <b>{shaper!.stats.inspected}</b>
            </div>
            <div className="stat">
              <span>{t('Задержано', 'Delayed')}</span>
              <b>{shaper!.stats.delayed}</b>
            </div>
            <div className="stat">
              <span>{t('Потеряно', 'Dropped')}</span>
              <b>{shaper!.stats.dropped}</b>
            </div>
            <div className="stat">
              <span>{t('С профилем', 'Shaped')}</span>
              <b>{shaper!.stats.shaped}</b>
            </div>
            <div className="stat">
              <span>{t('Дублировано', 'Duplicated')}</span>
              <b>{shaper!.stats.duplicated}</b>
            </div>
            <div className="stat">
              <span>{t('Без процесса', 'No process')}</span>
              <b>{shaper!.stats.unknown_process}</b>
            </div>
          </div>
        )}

        <div className="card-actions">
          <button
            className={`btn ${running ? 'danger' : 'primary'}`}
            disabled={busy || !shaper?.supported || (!running && !ready)}
            onClick={() =>
              shaper &&
              void run(
                () => (shaper.running ? api.stopInterception() : api.startInterception()),
                shaper.running
                  ? t('Перехват остановлен', 'Interception stopped')
                  : t('Перехват запущен', 'Interception started'),
              )
            }
          >
            {running ? t('Остановить перехват', 'Stop interception') : t('Запустить перехват', 'Start interception')}
          </button>
          {shaper?.supported && !shaper.elevated && (
            <button
              className="btn secondary"
              disabled={busy}
              onClick={() => void run(() => api.relaunchElevated())}
            >
              {t('Перезапустить как администратор', 'Restart as administrator')}
            </button>
          )}
          {shaper?.driver_path && (
            <span className="fine-print" style={{ margin: 0 }}>
              {t('Драйвер', 'Driver')}: <code>{shaper.driver_path}</code>
            </span>
          )}
        </div>
      </section>

      <section className="card stack-first">
        <div className="card-head">
          <div>
            <p className="eyebrow">{t('ПОРЯДОК ОБРАБОТКИ', 'EVALUATION ORDER')}</p>
            <h2 className="card-title">{t('Правила', 'Rules')}</h2>
            <p className="card-sub">
              {t(
                'Правила проверяются по порядку, первое совпадение выигрывает. Новое правило добавляется в начало списка. Поддерживаются шаблоны * и ?.',
                'Rules are evaluated in order; the first match wins. A new rule is added to the top of the list. * and ? wildcards are supported.',
              )}
            </p>
          </div>
          <Badge tone={rules.length ? 'accent' : 'neutral'}>
            {rules.length} {t('правил', 'rules')}
          </Badge>
        </div>

        {rules.length ? (
          <div className="rule-list">
            {rules.map(rule => (
              <div className="rule-row" key={rule.app}>
                <div className="rule-name">
                  <b>{rule.app}</b>
                  <small>
                    {rule.action === 'block'
                      ? t('Блокировать', 'Block')
                      : rule.action === 'bypass'
                        ? t('Не трогать', 'Bypass')
                        : t(`Профиль «${rule.profile}»`, `Profile "${rule.profile}"`)}
                  </small>
                </div>
                <Badge
                  tone={
                    rule.action === 'block' ? 'bad' : rule.action === 'bypass' ? 'neutral' : 'accent'
                  }
                >
                  {rule.action === 'shape' ? t('ЗАДЕРЖКА', 'SHAPE') : rule.action === 'block' ? t('БЛОК', 'BLOCK') : t('ПРОПУСК', 'BYPASS')}
                </Badge>
                <button
                  className="icon-button"
                  title={t('Удалить правило', 'Delete rule')}
                  disabled={busy}
                  onClick={() => void run(() => api.deleteRule(rule.app))}
                >
                  ✕
                </button>
              </div>
            ))}
          </div>
        ) : (
          <Empty>
            {t(
              'Правил пока нет. Добавьте программу ниже, например Teams.exe.',
              'No rules yet. Add an application below, for example Teams.exe.',
            )}
          </Empty>
        )}

        <div className="inline-form">
          <input
            className="input"
            value={manual}
            onChange={event => setManual(event.target.value)}
            placeholder="Teams.exe"
            aria-label={t('Имя или путь приложения', 'Application name or path')}
          />
          <select
            className="select"
            value={manualAction}
            onChange={event => setManualAction(event.target.value)}
          >
            <option value="block">{t('Блокировать', 'Block')}</option>
            {profiles.map(profile => (
              <option key={profile.name} value={`shape:${profile.name}`}>
                {t(`Профиль «${profile.name}»`, `Profile "${profile.name}"`)}
              </option>
            ))}
          </select>
          <button
            className="btn primary"
            disabled={busy || !manual.trim()}
            onClick={() => void assign(manual, manualAction)}
          >
            {t('Добавить правило', 'Add rule')}
          </button>
        </div>
      </section>

      <section className="card">
        <div className="card-head">
          <div>
            <p className="eyebrow">{t('ПРОЦЕССЫ', 'PROCESSES')}</p>
            <h2 className="card-title">{t('Запущенные приложения', 'Running applications')}</h2>
            <p className="card-sub">
              {t(
                `Показано ${groups.length}. Правило по имени действует на все экземпляры программы.`,
                `${groups.length} shown. A name-based rule covers every instance of the program.`,
              )}
            </p>
          </div>
        </div>

        <div className="toolbar">
          <label className="search">
            <span>⌕</span>
            <input
              value={query}
              onChange={event => setQuery(event.target.value)}
              placeholder={t('Найти по имени, пути или PID', 'Search by name, path or PID')}
            />
          </label>
          <label className="check">
            <input
              type="checkbox"
              checked={showSystem}
              onChange={event => setShowSystem(event.target.checked)}
            />
            <span>{t('Системные процессы', 'System processes')}</span>
          </label>
        </div>

        {groups.length ? (
          <div className="app-list">
            {groups.slice(0, 300).map(group => (
              <div className="app-row" key={group.key}>
                <span className={`app-avatar ${group.key.endsWith('.exe') ? '' : 'muted'}`} aria-hidden="true">
                  {group.name.slice(0, 2)}
                </span>
                <div>
                  <div className="app-name">
                    {group.name}
                    {group.connected && (
                      <i title={t('Есть TCP-соединение', 'Has a TCP connection')} />
                    )}
                  </div>
                  <span className="app-path" title={group.path}>
                    {group.path || t('Путь недоступен', 'Path unavailable')}
                  </span>
                </div>
                <span className="app-pid">
                  {group.pids.length > 1 ? `${group.pids.length}×` : group.pids[0]}
                </span>
                <select
                  className={`rule-select ${valueFor(group.key) ? 'assigned' : ''}`}
                  value={valueFor(group.key)}
                  disabled={busy}
                  onChange={event => void assign(group.key, event.target.value)}
                  aria-label={t('Правило для приложения', 'Rule for application')}
                >
                  <option value="">{t('Не управлять', 'Not controlled')}</option>
                  <option value="block">{t('Блокировать', 'Block')}</option>
                  {profiles.map(profile => (
                    <option key={profile.name} value={`shape:${profile.name}`}>
                      {t(`Профиль «${profile.name}»`, `Profile "${profile.name}"`)}
                    </option>
                  ))}
                  <option value="bypass">{t('Не трогать (исключение)', 'Bypass (exception)')}</option>
                </select>
              </div>
            ))}
          </div>
        ) : (
          <Empty>
            {loaded
              ? t('Нет процессов по заданному фильтру.', 'No processes match this filter.')
              : t('Загрузка списка процессов…', 'Loading processes…')}
          </Empty>
        )}

        <p className="card-hint">
          {t(
            'Перехват работает на уровне IP-пакетов, поэтому покрывает TCP и UDP — включая медиа Teams. Приложение должно быть запущено, пока работает перехват.',
            'Interception works at the IP layer, so it covers TCP and UDP — including Teams media. The application must be running while interception is active.',
          )}
        </p>
      </section>
    </>
  );
}
