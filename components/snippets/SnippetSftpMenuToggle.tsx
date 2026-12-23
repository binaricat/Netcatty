import React from 'react';
import { HostDetailsSettingRow } from '../host-details/HostDetailsSection';
import { Switch } from '../ui/switch';

interface SnippetSftpMenuToggleProps {
  t: (key: string) => string;
  checked: boolean;
  onCheckedChange: (checked: boolean) => void;
}

/** Opt a command snippet into the SFTP right-click "Scripts" submenu. */
export const SnippetSftpMenuToggle: React.FC<SnippetSftpMenuToggleProps> = ({
  t,
  checked,
  onCheckedChange,
}) => (
  <HostDetailsSettingRow
    label={t('snippets.field.showInSftpMenu')}
    hint={t('snippets.field.showInSftpMenuHint')}
  >
    <Switch
      checked={checked}
      onCheckedChange={onCheckedChange}
      aria-label={t('snippets.field.showInSftpMenu')}
    />
  </HostDetailsSettingRow>
);
