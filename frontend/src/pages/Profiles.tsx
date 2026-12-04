import React from 'react';
import { api } from '../api';
import { useApp } from '../state';
import { Badge, Empty, PageHeader } from '../ui';
import type { Profile } from '../types';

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
    hintRu: 'В перехвате добавляется к каждому пакету, в SOCKS5 — один раз на направление',
    hintEn: 'Per packet in interception mode, once per direction in SOCKS5',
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
    hintRu: 'В перехвате отбрасываются IP-пакеты, в SOCKS5 — фрагменты TCP-потока',
    hintEn: 'Drops IP packets in interception mode, TCP stream chunks in SOCKS5',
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

export function Profiles() {
  const { snapshot, run, busy, t } = useApp();
  const [renaming, setRenaming] = React.useState<{ from: string; value: string } | null>(null);
  const [editing, setEditing] = React.useState<{ original: string; draft: Profile } | null>(null);
  const profiles = snapshot?.settings.profiles ?? [];
  const active = snapshot?.settings.active_profile ?? '';
  const locked = busy || Boolean(snapshot?.running);

  function setNumber(key: NumericKey, raw: string, max: number) {
    if (!editing) return;
    const value = Math.min(max, Math.max(0, Math.trunc(Number(raw) || 0)));
    setEditing({ ...editing, draft: { ...editing.draft, [key]: value } });
  }

  return (
    <>
      <PageHeader
        eyebrow={t('НАБОРЫ ПАРАМЕТРОВ', 'PRESETS')}
        title={t('Профили сети', 'Network profiles')}
        description={t(
          'Профиль — это набор задержки, джиттера, потерь и лимита скорости. Один профиль можно назначить любому числу приложений.',
          'A profile is a set of latency, jitter, loss and bandwidth values. One profile can be assigned to any number of applications.',
        )}
        actions={
          <button
            className="btn primary"
            disabled={locked}
            onClick={() =>
              void run(() => api.createProfile(), t('Создан новый профиль', 'New profile created'))
            }
          >
            {t('Новый профиль', 'New profile')}
          </button>
        }
      />

      {profiles.length ? (
        <div className="profile-grid">
          {profiles.map(profile => {
            const isActive = profile.name === active;
            const isRenaming = renaming?.from === profile.name;
            const isEditing = editing?.original === profile.name;
            return (
              <section className={`profile-card ${isActive ? 'current' : ''}`} key={profile.name}>
                <div className="profile-head">
                  <div style={{ minWidth: 0 }}>
                    {isRenaming ? (
                      <input
                        className="profile-name-input"
                        autoFocus
                        value={renaming.value}
                        onChange={event =>
                          setRenaming({ from: profile.name, value: event.target.value })
                        }
                        onKeyDown={event => {
                          if (event.key === 'Enter') {
                            void run(
                              () => api.renameProfile(profile.name, renaming.value),
                              t('Профиль переименован', 'Profile renamed'),
                            ).then(() => setRenaming(null));
                          }
                          if (event.key === 'Escape') setRenaming(null);
                        }}
                      />
                    ) : (
                      <h2 className="profile-name">{profile.name}</h2>
                    )}
                    <p className="card-sub">
                      {isActive
                        ? t('Активный профиль', 'Active profile')
                        : t('Готов к назначению', 'Ready to assign')}
                    </p>
                  </div>
                  {isActive && <Badge tone="accent">{t('АКТИВЕН', 'ACTIVE')}</Badge>}
                </div>

                <div className="profile-stats">
                  <div className="profile-stat">
                    <span>{t('Задержка', 'Latency')}</span>
                    <b>{profile.latency_ms} ms</b>
                  </div>
                  <div className="profile-stat">
                    <span>{t('Джиттер', 'Jitter')}</span>
                    <b>{profile.jitter_ms} ms</b>
                  </div>
                  <div className="profile-stat">
                    <span>{t('Потери', 'Loss')}</span>
                    <b>{profile.loss_percent}%</b>
                  </div>
                  <div className="profile-stat">
                    <span>{t('Лимит', 'Limit')}</span>
                    <b>
                      {profile.max_bytes_per_second
                        ? `${Math.round(profile.max_bytes_per_second / 1024)} KB/s`
                        : t('Нет', 'None')}
                    </b>
                  </div>
                </div>

                {isEditing ? (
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
                              value={editing.draft[field.key]}
                              disabled={locked}
                              onChange={event => setNumber(field.key, event.target.value, field.max)}
                            />
                            <span className="unit">{field.unit}</span>
                          </div>
                        </div>
                      ))}
                    </div>
                    <div className="profile-actions">
                      <button
                        className="btn sm primary"
                        disabled={locked}
                        onClick={() =>
                          void run(
                            () => api.saveProfile(editing.draft),
                            t('Профиль сохранён', 'Profile saved'),
                          ).then(() => setEditing(null))
                        }
                      >
                        {t('Сохранить', 'Save')}
                      </button>
                      <button className="btn sm secondary" onClick={() => setEditing(null)}>
                        {t('Отмена', 'Cancel')}
                      </button>
                    </div>
                  </>
                ) : (
                  <div className="profile-actions">
                    {isActive ? (
                      <Badge tone="good">{t('ИСПОЛЬЗУЕТСЯ', 'IN USE')}</Badge>
                    ) : (
                      <button
                        className="btn sm secondary"
                        disabled={locked}
                        onClick={() => void run(() => api.selectProfile(profile.name))}
                      >
                        {t('Выбрать', 'Select')}
                      </button>
                    )}
                    <button
                      className="btn sm ghost"
                      disabled={locked}
                      onClick={() => setEditing({ original: profile.name, draft: { ...profile } })}
                    >
                      {t('Изменить', 'Edit')}
                    </button>
                    <button
                      className="btn sm ghost"
                      disabled={locked}
                      onClick={() => setRenaming({ from: profile.name, value: profile.name })}
                    >
                      {t('Переименовать', 'Rename')}
                    </button>
                    <button
                      className="btn sm ghost"
                      disabled={locked || profiles.length <= 1}
                      onClick={() => {
                        if (
                          !window.confirm(
                            t(
                              `Удалить профиль «${profile.name}»?`,
                              `Delete profile "${profile.name}"?`,
                            ),
                          )
                        )
                          return;
                        void run(() => api.deleteProfile(profile.name));
                      }}
                    >
                      {t('Удалить', 'Delete')}
                    </button>
                  </div>
                )}
              </section>
            );
          })}
        </div>
      ) : (
        <Empty>{t('Профилей нет.', 'No profiles.')}</Empty>
      )}

      <section className="card">
        <div className="card-head">
          <div>
            <p className="eyebrow">{t('ГДЕ ПРИМЕНЯЕТСЯ', 'WHERE IT APPLIES')}</p>
            <h2 className="card-title">{t('Назначение профилей', 'Profile assignment')}</h2>
            <p className="card-sub">
              {t(
                'SOCKS5 использует активный профиль. Перехват использует профиль из правила для конкретного приложения.',
                'SOCKS5 uses the active profile. Interception uses the profile named by each application rule.',
              )}
            </p>
          </div>
        </div>

        {snapshot?.settings.rules.length ? (
          <div className="rule-list">
            {snapshot.settings.rules.map(rule => (
              <div className="rule-row" key={rule.app}>
                <div className="rule-name">
                  <b>{rule.app}</b>
                  <small>
                    {rule.action === 'shape'
                      ? t(`Профиль «${rule.profile}»`, `Profile "${rule.profile}"`)
                      : rule.action === 'block'
                        ? t('Блокировать', 'Block')
                        : t('Не трогать', 'Bypass')}
                  </small>
                </div>
                <Badge
                  tone={
                    rule.action === 'block' ? 'bad' : rule.action === 'bypass' ? 'neutral' : 'accent'
                  }
                >
                  {rule.action === 'shape' ? t('ЗАДЕРЖКА', 'SHAPE') : rule.action === 'block' ? t('БЛОК', 'BLOCK') : t('ПРОПУСК', 'BYPASS')}
                </Badge>
              </div>
            ))}
          </div>
        ) : (
          <Empty>
            {t(
              'Правил нет: перехват ничего не меняет, пока не добавлено хотя бы одно правило.',
              'No rules: interception changes nothing until at least one rule exists.',
            )}
          </Empty>
        )}
      </section>
    </>
  );
}
