import React from 'react';
import { api } from '../api';
import { useApp } from '../state';
import { Badge, Stat } from '../ui';
import type { Page } from '../types';

export function Home({ go }: { go: (page: Page) => void }) {
  const { snapshot, draft, quality, setQuality, run, busy, t } = useApp();
  const shaper = snapshot?.shaper;
  const profile = draft;
  const ready = Boolean(shaper?.supported && shaper.driver_found && shaper.elevated);
  const running = Boolean(shaper?.running);
  const active = snapshot?.settings.profiles.find(
    item => item.name === snapshot.settings.active_profile,
  );

  const status = running
    ? { tone: 'good' as const, label: t('ПЕРЕХВАТ РАБОТАЕТ', 'INTERCEPTION RUNNING') }
    : shaper?.supported
      ? ready
        ? { tone: 'accent' as const, label: t('ГОТОВ К ЗАПУСКУ', 'READY TO START') }
        : { tone: 'warn' as const, label: t('НУЖНЫ ПРАВА АДМИНИСТРАТОРА', 'ADMIN RIGHTS REQUIRED') }
      : { tone: 'bad' as const, label: t('ПЕРЕХВАТ НЕДОСТУПЕН', 'INTERCEPTION UNAVAILABLE') };

  const toggleInterception = () => {
    if (!snapshot || !shaper) return;
    void run(
      () => (shaper.running ? api.stopInterception() : api.startInterception()),
      shaper.running
        ? t('Перехват остановлен', 'Interception stopped')
        : t('Перехват запущен', 'Interception started'),
    );
  };

  return (
    <>
      <section className={`hero ${running ? 'live' : ''}`}>
        <div>
          <Badge tone={status.tone}>{status.label}</Badge>
          <h1 className="hero-title">
            {t('Замедлите только выбранные приложения', 'Slow down only the apps you pick')}
          </h1>
          <p className="hero-copy">
            {shaper?.supported
              ? t(
                  'NetControl перехватывает пакеты выбранных программ и добавляет задержку, потери и ограничение скорости. Остальной трафик не меняется.',
                  'NetControl captures packets from the applications you select and adds latency, loss and a bandwidth cap. Everything else is untouched.',
                )
              : t(
                  'На этой системе доступен только явный SOCKS5: приложение должно само поддерживать прокси.',
                  'This system only supports an explicit SOCKS5 proxy: the app itself must support proxies.',
                )}
          </p>
          <div className="hero-stats">
            <Stat label={t('Обработано', 'Inspected')} value={running ? shaper!.stats.inspected : '—'} />
            <Stat
              label={t('Задержано', 'Delayed')}
              value={running ? shaper!.stats.delayed : '—'}
              tone={running && shaper!.stats.delayed > 0 ? 'good' : undefined}
            />
            <Stat label={t('Потеряно', 'Dropped')} value={running ? shaper!.stats.dropped : '—'} />
            <Stat label={t('С профилем', 'Shaped')} value={running ? shaper!.stats.shaped : '—'} />
          </div>
        </div>

        <div className="hero-side">
          <button
            className={`power ${running ? 'on' : ''}`}
            disabled={busy || !snapshot || !shaper?.supported || (!running && !ready)}
            onClick={toggleInterception}
          >
            <i className="dot" />
            {running
              ? t('Остановить перехват', 'Stop interception')
              : t('Запустить перехват', 'Start interception')}
          </button>
          <small>
            {running
              ? t(
                  'Правила применяются к новым пакетам сразу',
                  'Rules apply to new packets instantly',
                )
              : !shaper?.supported
                ? t('Доступен только SOCKS5', 'SOCKS5 only')
                : !shaper.elevated
                  ? t(
                      'Кнопка активна после перезапуска с правами администратора',
                      'The button unlocks after an elevated relaunch',
                    )
                  : !snapshot?.settings.rules.length
                    ? t(
                        'Правил нет — перехватывать пока нечего',
                        'No rules yet — there is nothing to capture',
                      )
                    : t('Перед запуском выберите приложения', 'Pick applications before starting')}
          </small>
        </div>
      </section>

      <div className="grid grid-2 stack">
        <section className="card">
          <div className="card-head">
            <div>
              <p className="eyebrow">{t('ПО ПРИЛОЖЕНИЯМ', 'PER APPLICATION')}</p>
              <h2 className="card-title">{t('Перехват пакетов', 'Packet interception')}</h2>
              <p className="card-sub">
                {shaper
                  ? t(shaper.message, shaper.message_en)
                  : t('Проверка состояния драйвера…', 'Checking the driver…')}
              </p>
            </div>
            {running ? (
              <Badge tone="good">{t('РАБОТАЕТ', 'RUNNING')}</Badge>
            ) : shaper?.supported ? (
              <Badge tone="warn">{t('ОСТАНОВЛЕН', 'STOPPED')}</Badge>
            ) : (
              <Badge tone="bad">{t('НЕТ', 'NO')}</Badge>
            )}
          </div>

          {shaper?.supported && !shaper.elevated && (
            <div className="banner warn">
              <b>{t('Нужны права администратора', 'Administrator rights required')}</b>
              <span>
                {t(
                  'Перехват открывает драйвер WinDivert, поэтому приложение нужно перезапустить от имени администратора.',
                  'Interception opens the WinDivert driver, so the app has to run as administrator.',
                )}
              </span>
            </div>
          )}

          <div className="diag-list">
            <div className="diag-row">
              <span>{t('Движок', 'Engine')}</span>
              <b>{shaper?.engine ?? '—'}</b>
            </div>
            <div className="diag-row">
              <span>{t('Драйвер', 'Driver')}</span>
              <b>
                {shaper?.driver_found
                  ? t('Найден', 'Found')
                  : shaper?.supported
                    ? t('Не найден', 'Missing')
                    : '—'}
              </b>
            </div>
          </div>

          <div className="card-actions">
            <button className="btn sm primary" onClick={() => go('apps')}>
              {t('Выбрать приложения', 'Choose applications')}
            </button>
            {shaper?.supported && !shaper.elevated && (
              <button
                className="btn sm secondary"
                disabled={busy}
                onClick={() => void run(() => api.relaunchElevated())}
              >
                {t('Перезапустить как администратор', 'Restart as administrator')}
              </button>
            )}
          </div>
        </section>

        <section className="card">
          <div className="card-head">
            <div>
              <p className="eyebrow">{t('ЯВНЫЙ ПРОКСИ', 'EXPLICIT PROXY')}</p>
              <h2 className="card-title">SOCKS5</h2>
              <p className="card-sub">
                {t(
                  'Работает только для программ, в которых вы сами указали этот прокси.',
                  'Works only for applications where you configure this proxy yourself.',
                )}
              </p>
            </div>
            {snapshot?.running ? (
              <Badge tone="good">{t('РАБОТАЕТ', 'RUNNING')}</Badge>
            ) : (
              <Badge>{t('ОСТАНОВЛЕН', 'STOPPED')}</Badge>
            )}
          </div>

          <div className="diag-list">
            <div className="diag-row">
              <span>{t('Адрес', 'Address')}</span>
              <code>{snapshot?.settings.listen ?? '127.0.0.1:1080'}</code>
            </div>
            <div className="diag-row">
              <span>{t('Профиль', 'Profile')}</span>
              <b>{snapshot?.settings.active_profile ?? '—'}</b>
            </div>
          </div>

          <div className="card-actions">
            <button
              className={`btn sm ${snapshot?.running ? 'danger' : 'secondary'}`}
              disabled={busy || !snapshot}
              onClick={() =>
                snapshot &&
                void run(
                  () =>
                    snapshot.running
                      ? api.stopProxy()
                      : api.startProxy(snapshot.settings.active_profile),
                  snapshot.running
                    ? t('Прокси остановлен', 'Proxy stopped')
                    : t('Прокси запущен', 'Proxy started'),
                )
              }
            >
              {snapshot?.running ? t('Остановить', 'Stop') : t('Запустить', 'Start')}
            </button>
          </div>
        </section>
      </div>

      <div className="grid grid-2 stack">
        {profile && (
          <section className="card">
            <div className="card-head">
              <div>
                <p className="eyebrow">{t('БЫСТРАЯ НАСТРОЙКА', 'QUICK CONTROL')}</p>
                <h2 className="card-title">
                  {t('Задержка профиля', 'Profile latency')}{' '}
                  <span className="quality-value">{quality}%</span>
                </h2>
                <p className="card-sub">
                  {t('Профиль', 'Profile')}: <b>{profile.name}</b> · {profile.latency_ms}{' '}
                  {t('мс', 'ms')}
                </p>
              </div>
            </div>
            <input
              className="slider"
              type="range"
              min="0"
              max="100"
              value={quality}
              disabled={busy || snapshot?.running}
              onChange={event => setQuality(Number(event.target.value))}
            />
            <div className="slider-scale">
              <span>{t('Медленнее', 'Slower')}</span>
              <span>{t('Без задержки', 'No delay')}</span>
            </div>
            <div className="card-actions">
              <button
                className="btn sm primary"
                disabled={busy || snapshot?.running || !draft}
                onClick={() =>
                  draft &&
                  void run(
                    () => api.saveProfile(draft),
                    t('Настройки профиля сохранены', 'Profile settings saved'),
                  )
                }
              >
                {t('Сохранить изменения', 'Save changes')}
              </button>
              <button className="btn sm secondary" onClick={() => go('profiles')}>
                {t('Все параметры', 'All parameters')}
              </button>
            </div>
            <p className="card-hint">
              {t(
                'Слайдер меняет только задержку. Джиттер, потери и лимит скорости — в профилях.',
                'The slider changes latency only. Jitter, loss and the bandwidth cap live in profiles.',
              )}
            </p>
          </section>
        )}

        <section className="card">
          <div className="card-head">
            <div>
              <p className="eyebrow">{t('АКТИВНЫЙ ПРОФИЛЬ', 'ACTIVE PROFILE')}</p>
              <h2 className="card-title">{t('Параметры сети', 'Network settings')}</h2>
              <p className="card-sub">
                {t(
                  'Профиль для SOCKS5 и новых правил по умолчанию.',
                  'The profile used by SOCKS5 and as the default for new rules.',
                )}
              </p>
            </div>
          </div>

          <div className="stat-grid">
            <Stat
              label={t('Задержка', 'Latency')}
              value={`${active?.latency_ms ?? '—'} ${t('мс', 'ms')}`}
            />
            <Stat
              label={t('Джиттер', 'Jitter')}
              value={`${active?.jitter_ms ?? '—'} ${t('мс', 'ms')}`}
            />
            <Stat
              label={t('Лимит скорости', 'Bandwidth limit')}
              value={
                active?.max_bytes_per_second
                  ? `${Math.round(active.max_bytes_per_second / 1024)} KB/s`
                  : t('Нет', 'None')
              }
            />
          </div>

          <div className="inline-form">
            <select
              className="select"
              disabled={!snapshot || snapshot.running || busy}
              value={snapshot?.settings.active_profile ?? ''}
              onChange={event => void run(() => api.selectProfile(event.target.value))}
            >
              {snapshot?.settings.profiles.map(item => (
                <option key={item.name} value={item.name}>
                  {item.name}
                </option>
              ))}
            </select>
            <button className="btn sm secondary" onClick={() => go('profiles')}>
              {t('Настроить', 'Configure')}
            </button>
          </div>
        </section>
      </div>

      <section className="card">
        <div className="card-head">
          <div>
            <p className="eyebrow">{t('ПЛАТФОРМА', 'PLATFORM')}</p>
            <h2 className="card-title">{snapshot?.platform.platform ?? t('Определяется', 'Detecting')}</h2>
            <p className="card-sub">
              {snapshot
                ? t(snapshot.platform.detail, snapshot.platform.detail_en)
                : t('Загружается информация о системе.', 'Loading system details.')}
            </p>
          </div>
          <Badge tone={snapshot?.shaper.supported ? 'good' : 'warn'}>
            {snapshot?.platform.mode ?? '—'}
          </Badge>
        </div>
        <div className="diag-list">
          <div className="diag-row">
            <span>{t('Правил', 'Rules')}</span>
            <b>{snapshot?.settings.rules.length ?? 0}</b>
          </div>
          <div className="diag-row">
            <span>{t('Профилей', 'Profiles')}</span>
            <b>{snapshot?.settings.profiles.length ?? 0}</b>
          </div>
          <div className="diag-row">
            <span>{t('Права администратора', 'Administrator rights')}</span>
            <b>{shaper?.elevated ? t('Есть', 'Yes') : t('Нет', 'No')}</b>
          </div>
        </div>
      </section>
    </>
  );
}
