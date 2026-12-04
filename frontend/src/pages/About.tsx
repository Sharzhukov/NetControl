import React from 'react';
import { useApp } from '../state';
import { Badge, PageHeader } from '../ui';

export function About() {
  const { t } = useApp();

  const rows: { platform: string; perApp: React.ReactNode; socks: string; note: string }[] = [
    {
      platform: 'Windows',
      perApp: <Badge tone="good">{t('Работает', 'Works')}</Badge>,
      socks: 'TCP CONNECT',
      note: t(
        'WinDivert на уровне NETWORK, нужны права администратора и WinDivert.dll. Покрывает TCP и UDP.',
        'WinDivert at the NETWORK layer; requires administrator rights and WinDivert.dll. Covers TCP and UDP.',
      ),
    },
    {
      platform: 'macOS',
      perApp: <Badge tone="bad">{t('Нет', 'No')}</Badge>,
      socks: 'TCP CONNECT',
      note: t(
        'Прозрачный перехват требует подписанной Network Extension и разрешений Apple; в этой сборке её нет.',
        'Transparent interception requires a signed Network Extension and Apple entitlements; not included.',
      ),
    },
    {
      platform: 'Linux',
      perApp: <Badge tone="bad">{t('Нет', 'No')}</Badge>,
      socks: 'TCP CONNECT',
      note: t(
        'Прозрачный перехват требует привилегированной интеграции с cgroups и nftables/eBPF; её нет.',
        'Transparent interception requires privileged cgroups and nftables/eBPF integration; not included.',
      ),
    },
  ];

  return (
    <>
      <PageHeader
        eyebrow={t('ИНФОРМАЦИЯ', 'INFORMATION')}
        title={t('О NetControl', 'About NetControl')}
        description={t(
          'Локальный инструмент для моделирования плохой сети у отдельных приложений.',
          'A local tool for simulating a bad network for individual applications.',
        )}
      />

      <div className="grid grid-2">
        <section className="card author-card">
          <div className="author-avatar">AS</div>
          <p className="eyebrow">{t('АВТОР', 'AUTHOR')}</p>
          <h2>Александр Шаржуков</h2>
          <p>
            {t(
              'NetControl — экспериментальный проект с открытым исходным кодом.',
              'NetControl is an experimental open-source project.',
            )}
          </p>
          <div className="contact-links">
            <a href="https://github.com/sharzhukov" target="_blank" rel="noreferrer">
              GitHub <span>↗</span>
            </a>
            <a href="https://t.me/sharzhukov" target="_blank" rel="noreferrer">
              Telegram <span>↗</span>
            </a>
            <a href="https://sharzhukov.com" target="_blank" rel="noreferrer">
              {t('Портфолио', 'Portfolio')} <span>↗</span>
            </a>
          </div>
        </section>

        <section className="card">
          <div className="card-head">
            <div>
              <p className="eyebrow">{t('ВОЗМОЖНОСТИ', 'CAPABILITIES')}</p>
              <h2 className="card-title">{t('Поддержка платформ', 'Platform support')}</h2>
            </div>
          </div>
          <div className="capability-table">
            <div className="capability-row head">
              <span>{t('Система', 'System')}</span>
              <span>{t('По приложениям', 'Per app')}</span>
              <span>SOCKS5</span>
            </div>
            {rows.map(row => (
              <div className="capability-row" key={row.platform}>
                <b>{row.platform}</b>
                <span>{row.perApp}</span>
                <span>{row.socks}</span>
                <small>{row.note}</small>
              </div>
            ))}
          </div>
        </section>
      </div>

      <section className="card">
        <div className="card-head">
          <div>
            <p className="eyebrow">{t('ГРАНИЦЫ', 'BOUNDARIES')}</p>
            <h2 className="card-title">{t('Что программа не делает', 'What the app does not do')}</h2>
          </div>
        </div>
        <ul className="plain-list">
          <li>
            {t(
              'Не меняет системные настройки прокси и не устанавливает службы.',
              'Does not change system proxy settings or install services.',
            )}
          </li>
          <li>
            {t(
              'Не создаёт правила брандмауэра и не перенаправляет трафик скрытно.',
              'Does not create firewall rules or redirect traffic silently.',
            )}
          </li>
          <li>
            {t(
              'Перехват работает только пока приложение запущено и останавливается вместе с ним.',
              'Interception runs only while the app is open and stops with it.',
            )}
          </li>
          <li>
            {t(
              'SOCKS5 не поддерживает UDP ASSOCIATE и аутентификацию.',
              'SOCKS5 does not support UDP ASSOCIATE or authentication.',
            )}
          </li>
        </ul>
        <p className="fine-print">NetControl · Apache-2.0 · 0.1.0</p>
      </section>
    </>
  );
}
