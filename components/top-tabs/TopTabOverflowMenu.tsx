import { Check, MoreHorizontal, Plus } from 'lucide-react';
import React, { useState } from 'react';
import { useI18n } from '../../application/i18n/I18nProvider';
import { activeTabStore, useActiveTabId } from '../../application/state/activeTabStore';
import { useSessionPresentationVersion } from '../../application/state/sessionPresentationStore';
import { Button } from '../ui/button';
import { Dropdown, DropdownContent, DropdownTrigger } from '../ui/dropdown';

export interface OverflowTab {
  id: string;
  label: string;
  activate?: () => void;
}

const itemClass = 'flex w-full items-center gap-2 rounded-sm px-2 py-1.5 text-left text-sm hover:bg-foreground/10 focus-visible:bg-foreground/10';

function TabChoices({ getTabs, onClose }: { getTabs: () => OverflowTab[]; onClose: () => void }) {
  const activeId = useActiveTabId();
  useSessionPresentationVersion();
  return getTabs().map(({ id, label, activate }) => (
    <button
      key={id}
      type="button"
      role="menuitemradio"
      aria-checked={id === activeId}
      className={itemClass}
      onClick={() => {
        onClose();
        if (activate) activate();
        else activeTabStore.setActiveTabId(id);
      }}
    >
      <span className="w-4 shrink-0">{id === activeId && <Check size={14} />}</span>
      <span className="truncate" title={label}>{label}</span>
    </button>
  ));
}

export function TopTabOverflowMenu({ getTabs, onOpenQuickSwitcher }: {
  getTabs: () => OverflowTab[];
  onOpenQuickSwitcher: () => void;
}) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  return (
    <Dropdown open={open} onOpenChange={setOpen}>
      <DropdownTrigger asChild>
        <Button
          variant="ghost"
          size="icon"
          className="h-7 w-7 flex-shrink-0 app-no-drag self-end top-tab-utility-btn"
          style={{ color: 'var(--top-tabs-muted, hsl(var(--muted-foreground)))' }}
          aria-haspopup="menu"
          data-state={open ? 'open' : 'closed'}
          aria-expanded={open}
          aria-label={t('topTabs.moreTabs')}
          title={t('topTabs.moreTabs')}
        >
          <MoreHorizontal size={14} />
        </Button>
      </DropdownTrigger>
      <DropdownContent align="end" keyboardNavigation className="app-no-drag w-64 max-h-[65vh] overflow-y-auto">
        <TabChoices getTabs={getTabs} onClose={() => setOpen(false)} />
        <button type="button" role="menuitem" className={`${itemClass} mt-1 border-t`} onClick={() => {
          setOpen(false);
          onOpenQuickSwitcher();
        }}>
          <Plus size={14} />{t('topTabs.openQuickSwitcher')}
        </button>
      </DropdownContent>
    </Dropdown>
  );
}
