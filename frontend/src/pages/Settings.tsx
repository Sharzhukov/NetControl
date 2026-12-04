import React from 'react';
import { api } from '../api';
import { useApp } from '../state';
import { Badge, PageHeader } from '../ui';
import type { DoctorReport, Profile } from '../types';

type NumericKey = Exclude<keyof Profile, 'name'>;

interface Field {
  key: NumericKey;
  max: number;
  unit: string;
  titleRu: string;
  titleEn: string;
  hintRu: string;
  hintEn: string;
}

const FIELDS: Field[] = [
  {
    key: 'latency_ms',
    max: 60000,
    unit: 'ms',
    titleRu: 'Задержка',
    titleEn: 'Latency',
    hintRu: 'В перехвате — к каждому пакету, в SOCKS5 — раз на направление',
    hintEn: 'Per packet in interception, once per direction in SOCKS5',
  },
  {
    key: 'jitter_ms',
    max: 60000,
    unit: 'ms',
    titleRu: 'Джиттер',
    titleEn: 'Jitter',
    hintRu: 'Случайная добавка 0…N мс к задержке',
    hintEn: 'Random 0…N ms added to the delay',
  },
  {
    key: 'loss_percent',
    max: 100,
    unit: '%',
    titleRu: 'Потери',
    titleEn: 'Loss',
    hintRu: 'Перехват отбрасывает IP-пакеты, SOCKS5 — фрагменты TCP-потока',
    hintEn: 'Drops IP packets in interception, TCP chunks in SOCKS5',
  },
  {
    key: 'duplicate_percent',
    max: 100,
    unit: '%',
    titleRu: 'Дублирование',
    titleEn: 'Duplication',
    hintRu: 'Только перехват: отправляет копию пакета',
    hintEn: 'Interception only: sends a copy of the packet',
  },
  {
    key: 'max_bytes_per_second',
    max: 100000000,
    unit: 'B/s',
    titleRu: 'Лимит скорости',
    titleEn: 'Bandwidth limit',
    hintRu: 'На направление; 0 — без ограничения',
    hintEn: 'Per direction; 0 — unlimited',
  },
];

export function Settings() {
  const { snapshot, draft, setDraft, run, busy, t } = useApp();
  const [doctor, setDoctor] = React.useState<DoctorReport | null>(null);
  const shaper = snapshot?.shaper;
  const locked = Boolean(snapshot?.running) || busy;

  function setNumber(key: NumericKey, raw: string, max: number) {
    if (!draft) return;
    const value = Math.min(max, Math.max(0, Math.trunc(Number(raw) || 0)));
    setDraft({ ...draft, [key]: value });
  }

  return (
    <>
      <PageHeader
        eyebrow={t('РАСШИРЕННЫЕ ПАРАМЕТРЫ', 'ADVANCED CONTROLS')}
        title={t('Настройки', 'Settings')}
        description={t(
          'Полный доступ к параметрам активного профиля, состоянию движка и диагностике.',
          'Full access to the active profile, engine state and diagnostics.',
        )}
      />

      <section className="banner">
        <b>
          {t(
            'Задержка в SOCKS5 применяется один раз на направление, в перехвате — к каждому пакету.',
            'Latency is applied once per direction in SOCKS5, to every packet in interception.',
          )}
        </b>
        <span>
          {t(
            'Потери в SOCKS5 удаляют фрагменты TCP-потока и могут повредить данные. Для обычного использования оставьте 0%.',
            'Loss in SOCKS5 discards TCP stream chunks and may corrupt data. Keep it at 0% for normal use.',
          )}
        </span>
      </section>

      <div className="grid grid-2 stack">
        <section className="card">
          <div className="card-head">
            <div>
              <p className="eyebrow">{t('АКТИВНЫЙ ПРОФИЛЬ', 'ACTIVE PROFILE')}</p>
              <h2 className="card-title">{draft?.name ?? t('Профиль не выбран', 'No profile selected')}</h2>
              <p className="card-sub">
                {t(
                  'Изменения применяются после сохранения. Пока перехват или прокси работает, параметры заблокированы.',
                  'Changes apply after saving. Parameters are locked while interception or the proxy runs.',
                )}
              </p>
            </div>
          </div>

          {draft ? (
            <>
              <div className="edit-grid">
                {FIELDS.map(field => (
                  <div className="edit-row" key={field.key}>
                    <div>
                      <b>{t(field.titleRu, field.titleEn)}</b>
                      <small>{t(field.hintRu, field.hintEn)}</small>
                    </div>
                    <div className="control">
                      <input
                        className="number-input"
                        type="number"
                        min="0"
                        max={field.max}
                        value={draft[field.key]}
                        disabled={locked}
                        onChange={event => setNumber(field.key, event.target.value, field.max)}
                      />
                      <span className="unit">{field.unit}</span>
                    </div>
                  </div>
                ))}
              </div>
              <div className="card-actions">
                <button
                  className="btn primary"
                  disabled={locked}
                  onClick={() =>
                    void run(() => api.saveProfile(draft), t('Профиль сохранён', 'Profile saved'))
                  }
                >
                  {t('Сохранить профиль', 'Save profile')}
                </button>
              </div>
            </>
          ) : (
            <p className="fine-print">{t('Профиль не выбран.', 'No profile selected.')}</p>
          )}
        </section>

        <div className="stack">
          <section className="card">
            <div className="card-head">
              <div>
                <p className="eyebrow">{t('ДИАГНОСТИКА', 'DIAGNOSTICS')}</p>
                <h2 className="card-title">{t('Состояние', 'Status')}</h2>
              </div>
            </div>
            <div className="diag-list">
              <div className="diag-row">
                <span>{t('Слушатель SOCKS5', 'SOCKS5 listener')}</span>
                <code>{snapshot?.settings.listen ?? '—'}</code>
              </div>
              <div className="diag-row">
                <span>SOCKS5</span>
                <b>{snapshot?.running ? t('Запущен', 'Running') : t('Остановлен', 'Stopped')}</b>
              </div>
              <div className="diag-row">
                <span>{t('Перехват', 'Interception')}</span>
                <b>
                  {shaper?.running
                    ? t('Запущен', 'Running')
                    : shaper?.supported
                      ? t('Остановлен', 'Stopped')
                      : t('Недоступен', 'Unavailable')}
                </b>
              </div>
              <div className="diag-row">
                <span>{t('Движок', 'Engine')}</span>
                <b>{shaper?.engine ?? '—'}</b>
              </div>
              <div className="diag-row">
                <span>{t('Права администратора', 'Administrator rights')}</span>
                <b>
                  {shaper?.elevated ? (
                    <Badge tone="good">{t('ЕСТЬ', 'YES')}</Badge>
                  ) : (
                    <Badge tone="warn">{t('НЕТ', 'NO')}</Badge>
                  )}
                </b>
              </div>
              <div className="diag-row">
                <span>{t('Лимит соединений', 'Connection limit')}</span>
                <b>{snapshot?.settings.max_connections ?? '—'}</b>
              </div>
              <div className="diag-row">
                <span>{t('Тайм-аут простоя', 'Idle timeout')}</span>
                <b>
                  {snapshot
                    ? snapshot.settings.idle_timeout_secs
                      ? `${snapshot.settings.idle_timeout_secs} ${t('с', 's')}`
                      : t('Выключен', 'Off')
                    : '—'}
                </b>
              </div>
            </div>
          </section>

          <section className="card">
            <div className="card-head">
              <div>
                <p className="eyebrow">{t('ПРОВЕРКА ДРАЙВЕРА', 'DRIVER CHECK')}</p>
                <h2 className="card-title">{t('Диагностика движка', 'Engine diagnostics')}</h2>
              </div>
              <button
                className="btn sm secondary"
                disabled={busy}
                onClick={() => void run(async () => setDoctor(await api.doctor()))}
              >
                {t('Проверить', 'Check')}
              </button>
            </div>
            {doctor ? (
              <div className="diag-list">
                <div className="diag-row">
                  <span>{t('Поддержка', 'Supported')}</span>
                  <b>{doctor.supported ? t('Да', 'Yes') : t('Нет', 'No')}</b>
                </div>
                <div className="diag-row">
                  <span>{t('DLL загружена', 'DLL loaded')}</span>
                  <b>{doctor.driver_loaded ? t('Да', 'Yes') : t('Нет', 'No')}</b>
                </div>
                <div className="diag-row">
                  <span>WinDivert64.sys</span>
                  <b>{doctor.driver_sys_found ? t('Найден', 'Found') : t('Нет', 'Missing')}</b>
                </div>
                <div className="diag-row">
                  <span>{t('Можно открыть', 'Can open')}</span>
                  <b>{doctor.can_open ? t('Да', 'Yes') : t('Нет', 'No')}</b>
                </div>
                <div className="diag-row">
                  <span>{t('Каталог', 'Directory')}</span>
                  <code>{doctor.driver_path ?? '—'}</code>
                </div>
                {doctor.message && <p className="fine-print">{doctor.message}</p>}
              </div>
            ) : (
              <p className="fine-print">
                {t(
                  'Проверка покажет, найден ли WinDivert и может ли приложение открыть драйвер.',
                  'The check reports whether WinDivert is present and whether the app can open the driver.',
                )}
              </p>
            )}
          </section>
        </div>
      </div>

      {shaper?.running && (
        <section className="card">
          <div className="card-head">
            <div>
              <p className="eyebrow">{t('СЧЁТЧИКИ', 'COUNTERS')}</p>
              <h2 className="card-title">{t('Пакеты', 'Packets')}</h2>
            </div>
          </div>
          <div className="stat-grid">
            <div className="stat">
              <span>{t('Обработано', 'Inspected')}</span>
              <b>{shaper.stats.inspected}</b>
            </div>
            <div className="stat">
              <span>{t('Задержано', 'Delayed')}</span>
              <b>{shaper.stats.delayed}</b>
            </div>
            <div className="stat">
              <span>{t('Потеряно', 'Dropped')}</span>
              <b>{shaper.stats.dropped}</b>
            </div>
            <div className="stat">
              <span>{t('Дублировано', 'Duplicated')}</span>
              <b>{shaper.stats.duplicated}</b>
            </div>
            <div className="stat">
              <span>{t('С профилем', 'Shaped')}</span>
              <b>{shaper.stats.shaped}</b>
            </div>
            <div className="stat">
              <span>{t('Без процесса', 'No process')}</span>
              <b>{shaper.stats.unknown_process}</b>
            </div>
          </div>
        </section>
      )}

      <section className="card">
        <div className="card-head">
          <div>
            <p className="eyebrow">{t('ФАЙЛ НАСТРОЕК', 'CONFIG FILE')}</p>
            <h2 className="card-title">{t('Хранение и сброс', 'Storage and reset')}</h2>
            <p className="card-sub">
              {t(
                'Настройки лежат в %APPDATA%\\NetControl\\config.toml и сохраняются атомарно. Переменная NETCONTROL_CONFIG переопределяет путь.',
                'Settings live in %APPDATA%\\NetControl\\config.toml and are saved atomically. NETCONTROL_CONFIG overrides the path.',
              )}
            </p>
          </div>
        </div>
        <div className="card-actions">
          <button
            className="btn secondary"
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
      </section>
    </>
  );
}
