/**
 * Settings HashiCorp Vault Tab - global defaults for hosts that read SSH keys from Vault.
 */
import React, { useState } from "react";
import { useI18n } from "../../../application/i18n/I18nProvider";
import {
  DEFAULT_HASHICORP_VAULT_OIDC_PATH,
  HASHICORP_VAULT_OIDC_PATH_PRESETS,
} from "../../../domain/hashicorpVault";
import {
  readHashicorpVaultGlobalSettings,
  writeHashicorpVaultGlobalSettings,
} from "../../../infrastructure/services/hashicorpVaultGlobalSettings";
import { Input } from "../../ui/input";
import { Select, SectionHeader, SettingCard, SettingHint, SettingRow, SettingsAnchor, SettingsTabContent } from "../settings-ui";

const CUSTOM_OIDC_PATH = "__custom__";

const SettingsHashicorpVaultTab: React.FC = () => {
  const { t } = useI18n();
  const [settings, setSettings] = useState(readHashicorpVaultGlobalSettings);
  const [customOidcPath, setCustomOidcPath] = useState(
    () => !HASHICORP_VAULT_OIDC_PATH_PRESETS.includes(settings.oidcPath),
  );

  const updateSettings = (patch: Partial<typeof settings>) => {
    writeHashicorpVaultGlobalSettings(patch);
    setSettings((previous) => ({ ...previous, ...patch }));
  };

  const oidcPathOptions = [
    ...HASHICORP_VAULT_OIDC_PATH_PRESETS.map((value) => ({ value, label: value })),
    { value: CUSTOM_OIDC_PATH, label: t("settings.hashicorpVault.oidcPath.custom") },
  ];

  return (
    <SettingsTabContent value="hashicorp-vault">
      <SectionHeader title={t("settings.hashicorpVault.title")} />
      <SettingCard divided>
        <SettingsAnchor anchorId="hashicorp-vault-address">
          <SettingRow
            label={t("settings.hashicorpVault.address")}
            description={t("settings.hashicorpVault.address.desc")}
          >
            <Input
              className="h-8 w-72 font-mono text-xs"
              placeholder="https://vault.example.com"
              value={settings.address}
              onChange={(event) => updateSettings({ address: event.target.value })}
            />
          </SettingRow>
        </SettingsAnchor>
        <SettingsAnchor anchorId="hashicorp-vault-oidc-path">
          <SettingRow
            label={t("settings.hashicorpVault.oidcPath")}
            description={t("settings.hashicorpVault.oidcPath.desc")}
          >
            <div className="flex items-center gap-2">
              <Select
                value={customOidcPath ? CUSTOM_OIDC_PATH : settings.oidcPath}
                options={oidcPathOptions}
                onChange={(value) => {
                  if (value === CUSTOM_OIDC_PATH) {
                    setCustomOidcPath(true);
                    updateSettings({ oidcPath: "" });
                    return;
                  }
                  setCustomOidcPath(false);
                  updateSettings({ oidcPath: value });
                }}
              />
              {customOidcPath && (
                <Input
                  className="h-8 w-40 font-mono text-xs"
                  placeholder={DEFAULT_HASHICORP_VAULT_OIDC_PATH}
                  value={settings.oidcPath}
                  onChange={(event) => updateSettings({ oidcPath: event.target.value })}
                />
              )}
            </div>
          </SettingRow>
        </SettingsAnchor>
      </SettingCard>
      <SettingHint>{t("settings.hashicorpVault.hint")}</SettingHint>
    </SettingsTabContent>
  );
};

export default SettingsHashicorpVaultTab;
