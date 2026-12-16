import { useEffect, useState } from 'react';
import { Mic, Trash2 } from 'lucide-react';
import { action } from '../../lib/api';
import { getVoiceLang, setVoiceLang, VOICE_LANGS } from '../../lib/voice';
import { SettingRow } from './SettingRow';
import { SettingsSection } from './SettingsSection';
import { VoiceInstall } from '../VoiceInstall';

export function VoiceSection({ call, notify }) {
  const [status, setStatus] = useState(null);
  const [lang, setLang] = useState(getVoiceLang);
  useEffect(() => {
    call('voiceStatus').then(setStatus, () => {});
  }, []);
  const model = status?.models.find((m) => m.id === status.model);
  return (
    <SettingsSection
      id="voice"
      icon={Mic}
      title="Voz"
      description="Dite no lugar de digitar: o microfone da caixa de mensagem transcreve a sua fala no seu PC e coloca o texto onde está o cursor, sem enviar."
    >
      {status && (
        <>
          <SettingRow
            title={
              status.installed
                ? 'Motor de voz instalado' + (model ? ' · modelo ' + model.label : '')
                : 'Motor de voz não instalado'
            }
            description={
              status.installed
                ? 'whisper.cpp rodando só neste PC. O áudio nunca sai daqui.'
                : 'Baixa o whisper.cpp (GitHub) e um modelo de voz (Hugging Face), só quando você pedir. Cada arquivo é conferido por SHA-256.'
            }
          >
            {status.installed && (
              <button
                className="secondary-button"
                data-action="voice-remove"
                onClick={action(async () => {
                  setStatus(await call('voiceRemove'));
                  notify('Motor de voz removido');
                })}
              >
                <Trash2 size={15} />
                Remover
              </button>
            )}
          </SettingRow>
          {!status.installed && <VoiceInstall call={call} status={status} onDone={setStatus} />}
          <SettingRow
            title="Idioma da fala"
            description="Em português é mais preciso; “Detectar” serve para quem alterna idiomas."
          >
            <select
              className="voice-lang"
              aria-label="Idioma da fala"
              value={lang}
              onChange={(e) => {
                setVoiceLang(e.target.value);
                setLang(getVoiceLang());
              }}
            >
              {VOICE_LANGS.map(([id, name]) => (
                <option key={id} value={id}>
                  {name}
                </option>
              ))}
            </select>
          </SettingRow>
          {status.installed && status.models.length > 1 && (
            <>
              <SettingRow
                title="Trocar o modelo"
                description="O Small entende melhor o português, mas ocupa mais espaço e demora mais."
              >
                <span />
              </SettingRow>
              <VoiceInstall call={call} status={status} onDone={setStatus} />
            </>
          )}
        </>
      )}
    </SettingsSection>
  );
}
