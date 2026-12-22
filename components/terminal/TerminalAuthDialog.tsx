import { BadgeCheck, ChevronDown, Eye, EyeOff, Key, KeyRound, Lock, Unplug, UserRound } from 'lucide-react';
import React from 'react';
import { useI18n } from '../../application/i18n/I18nProvider';
import { cn } from '../../lib/utils';
import { Identity, SSHKey } from '../../types';
import { listPasswordAuthIdentities } from '../../domain/authIdentityPicker';
import { Button } from '../ui/button';
import { Input } from '../ui/input';
import { Label } from '../ui/label';
import { Dropdown, DropdownContent, DropdownTrigger } from '../ui/dropdown';
import { Popover, PopoverContent, PopoverTrigger } from '../ui/popover';

export type TerminalAuthMethod = 'password' | 'key' | 'certificate' | 'agent';

const authTabs = [
    { method: 'password', icon: Lock, label: 'terminal.auth.password' },
    { method: 'key', icon: Key, label: 'terminal.auth.sshKey' },
    { method: 'agent', icon: KeyRound, label: 'terminal.auth.sshAgent' },
] as const;

export interface TerminalAuthDialogProps {
    authMethod: TerminalAuthMethod;
    setAuthMethod: (method: TerminalAuthMethod) => void;
    authUsername: string;
    setAuthUsername: (username: string) => void;
    authPassword: string;
    setAuthPassword: (password: string) => void;
    authKeyId: string | null;
    setAuthKeyId: (keyId: string | null) => void;
    authPassphrase: string;
    setAuthPassphrase: (passphrase: string) => void;
    showAuthPassphrase: boolean;
    setShowAuthPassphrase: (show: boolean) => void;
    showAuthPassword: boolean;
    setShowAuthPassword: (show: boolean) => void;
    authRetryMessage: string | null;
    keys: SSHKey[];
    /** Keychain password identities offered for reuse on re-authentication (#3475). */
    identities?: Identity[];
    selectedIdentityId?: string | null;
    onSelectIdentity?: (identityId: string) => void;
    onSubmit: () => void;
    onSubmitWithoutSave?: () => void;
    onCancel: () => void;
    isValid: boolean;
}

export const TerminalAuthDialog: React.FC<TerminalAuthDialogProps> = ({
    authMethod,
    setAuthMethod,
    authUsername,
    setAuthUsername,
    authPassword,
    setAuthPassword,
    authKeyId,
    setAuthKeyId,
    authPassphrase,
    setAuthPassphrase,
    showAuthPassphrase,
    setShowAuthPassphrase,
    showAuthPassword,
    setShowAuthPassword,
    authRetryMessage,
    keys,
    identities,
    selectedIdentityId,
    onSelectIdentity,
    onSubmit,
    onSubmitWithoutSave,
    onCancel,
    isValid,
}) => {
    const { t } = useI18n();
    const handleContinue = onSubmitWithoutSave ?? onSubmit;
    const handleKeyDown = (e: React.KeyboardEvent) => {
        if (e.key === 'Enter' && !e.nativeEvent.isComposing && isValid) {
            handleContinue();
        }
    };

    // Show all keys (both regular keys and certificates) in the single key picker.
    const selectableKeys = React.useMemo(
        () => keys.filter((k) => k.category === 'key' || Boolean(k.certificate?.trim())),
        [keys],
    );

    const [keyDropdownOpen, setKeyDropdownOpen] = React.useState(false);
    const [submitOptionsOpen, setSubmitOptionsOpen] = React.useState(false);
    const [identityDropdownOpen, setIdentityDropdownOpen] = React.useState(false);

    const selectedKey = authKeyId ? keys.find((k) => k.id === authKeyId) : null;

    // Password identities reusable on re-authentication (#3475). Only rendered
    // when at least one usable saved password exists; manual entry stays.
    const passwordIdentities = React.useMemo(
        () => listPasswordAuthIdentities(identities),
        [identities],
    );
    const selectedIdentity = selectedIdentityId
        ? passwordIdentities.find((identity) => identity.id === selectedIdentityId && identity.username === authUsername)
        : null;

    const handleSelectIdentity = (identity: Identity) => {
        onSelectIdentity?.(identity.id);
        setIdentityDropdownOpen(false);
    };

    return (
        <>
            <div className="flex gap-1 p-1 bg-secondary/65 rounded-xl border border-border/50">
                {authTabs.map(({ method, icon: Icon, label }) => {
                    const active = authMethod === method || (method === 'key' && authMethod === 'certificate');
                    return (
                        <button
                            key={method}
                            type="button"
                            aria-pressed={active}
                            className={cn(
                                "flex-1 flex items-center justify-center gap-1.5 py-1.5 text-xs font-medium rounded-lg transition-all",
                                active
                                    ? "bg-background text-foreground shadow-sm"
                                    : "text-muted-foreground hover:text-foreground hover:bg-background/40"
                            )}
                            onClick={() => setAuthMethod(method)}
                        >
                            <Icon size={13} className="shrink-0" />
                            {t(label)}
                        </button>
                    );
                })}
            </div>

            {/* Auth retry error message */}
            {authRetryMessage && (
                <div className="flex items-center gap-2.5 rounded-xl border border-destructive/20 bg-destructive/7 px-3 py-2.5 text-xs text-foreground/90">
                    <div className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-destructive/12 text-destructive">
                        <Unplug size={11} />
                    </div>
                    <div className="min-w-0 leading-4 text-destructive/95">
                        {authRetryMessage}
                    </div>
                </div>
            )}

            <div className="space-y-3">
                <div className="space-y-2">
                    <Label htmlFor="auth-username">{t("terminal.auth.username")}</Label>
                    <Input
                        id="auth-username"
                        value={authUsername}
                        onChange={(e) => setAuthUsername(e.target.value)}
                        placeholder={t("terminal.auth.username.placeholder")}
                        onKeyDown={handleKeyDown}
                    />
                </div>

                {authMethod === 'agent' ? (
                    <div className="flex items-start gap-2.5 rounded-lg border border-border/50 bg-secondary/40 px-3 py-2.5 text-xs text-muted-foreground">
                        <KeyRound size={14} className="mt-0.5 shrink-0 text-primary" />
                        <span className="leading-relaxed">
                            {t("terminal.auth.sshAgentHint")}
                        </span>
                    </div>
                ) : authMethod === 'password' ? (
                    <div className="space-y-2">
                        <Label htmlFor="auth-password">{t("terminal.auth.passwordLabel")}</Label>
                        <div className="relative">
                            <Input
                                id="auth-password"
                                type={showAuthPassword ? 'text' : 'password'}
                                value={selectedIdentity ? '' : authPassword}
                                onChange={(e) => setAuthPassword(e.target.value)}
                                placeholder={selectedIdentity ? t("terminal.auth.selectIdentity") : t("terminal.auth.password.placeholder")}
                                className={cn("pr-10", authRetryMessage && "border-destructive/50")}
                                autoFocus={!!authRetryMessage}
                                onKeyDown={handleKeyDown}
                            />
                            <button
                                type="button"
                                className="absolute right-3 top-1/2 -translate-y-1/2 text-muted-foreground hover:text-foreground"
                                onClick={() => setShowAuthPassword(!showAuthPassword)}
                                disabled={Boolean(selectedIdentity)}
                            >
                                {showAuthPassword ? <EyeOff size={16} /> : <Eye size={16} />}
                            </button>
                        </div>
                        {onSelectIdentity && passwordIdentities.length > 0 && (
                            <Popover open={identityDropdownOpen} onOpenChange={setIdentityDropdownOpen}>
                                <PopoverTrigger asChild>
                                    <button
                                        type="button"
                                        className={cn(
                                            "w-full flex items-center gap-2.5 px-3 py-2 rounded-lg border transition-colors text-left",
                                            selectedIdentity
                                                ? "border-primary bg-primary/5"
                                                : "border-border/50 hover:bg-secondary/50"
                                        )}
                                    >
                                        <div className="h-6 w-6 rounded-md flex items-center justify-center shrink-0 bg-primary/20 text-primary">
                                            <UserRound size={12} />
                                        </div>
                                        <span
                                            className={cn(
                                                "flex-1 min-w-0 truncate text-sm",
                                                selectedIdentity ? "font-medium" : "text-muted-foreground"
                                            )}
                                        >
                                            {selectedIdentity
                                                ? selectedIdentity.label
                                                : t("terminal.auth.selectIdentity")}
                                        </span>
                                        {selectedIdentity?.username && (
                                            <span className="shrink-0 font-mono text-xs text-muted-foreground">
                                                {selectedIdentity.username}
                                            </span>
                                        )}
                                        <ChevronDown size={14} className="text-muted-foreground shrink-0" />
                                    </button>
                                </PopoverTrigger>
                                <PopoverContent className="p-1" align="start" style={{ width: 'var(--radix-popover-trigger-width)' }}>
                                    <div className="max-h-60 overflow-y-auto">
                                        {passwordIdentities.map((identity) => (
                                            <button
                                                key={identity.id}
                                                className={cn(
                                                    "w-full flex items-center gap-3 px-3 py-2 rounded-md transition-colors text-left",
                                                    selectedIdentity?.id === identity.id
                                                        ? "bg-primary/10 text-primary"
                                                        : "hover:bg-secondary/80"
                                                )}
                                                onClick={() => handleSelectIdentity(identity)}
                                            >
                                                <div className="h-7 w-7 rounded-md flex items-center justify-center shrink-0 bg-primary/20 text-primary">
                                                    <UserRound size={12} />
                                                </div>
                                                <div className="flex-1 min-w-0">
                                                    <div className="text-sm font-medium truncate">{identity.label}</div>
                                                    {identity.username && (
                                                        <div className="text-xs text-muted-foreground truncate">{identity.username}</div>
                                                    )}
                                                </div>
                                                <span className="shrink-0 font-mono text-xs text-muted-foreground">{'\u2022'.repeat(8)}</span>
                                            </button>
                                        ))}
                                    </div>
                                </PopoverContent>
                            </Popover>
                        )}
                    </div>
                ) : (
                    <>
                        <div className="space-y-2">
                            <Label>{t("terminal.auth.selectKey")}</Label>
                            {selectableKeys.length === 0 ? (
                                <div className="text-sm text-muted-foreground p-3 border border-dashed border-border/60 rounded-lg text-center">
                                    {t("terminal.auth.noKeysHint")}
                                </div>
                            ) : (
                                <Popover open={keyDropdownOpen} onOpenChange={setKeyDropdownOpen}>
                                    <PopoverTrigger asChild>
                                        <button
                                            className={cn(
                                                "w-full flex items-center gap-3 px-3 py-2.5 rounded-lg border transition-colors text-left",
                                                selectedKey
                                                    ? "border-primary bg-primary/5"
                                                    : "border-border/50 hover:bg-secondary/50"
                                            )}
                                        >
                                            {selectedKey ? (
                                                <>
                                                    <div className={cn(
                                                        "h-8 w-8 rounded-lg flex items-center justify-center shrink-0",
                                                        selectedKey.certificate?.trim()
                                                            ? "bg-emerald-500/20 text-emerald-500"
                                                            : "bg-primary/20 text-primary"
                                                    )}>
                                                        {selectedKey.certificate?.trim()
                                                            ? <BadgeCheck size={14} />
                                                            : <Key size={14} />}
                                                    </div>
                                                    <div className="flex-1 min-w-0">
                                                        <div className="text-sm font-medium truncate">{selectedKey.label}</div>
                                                        <div className="text-xs text-muted-foreground">
                                                            {selectedKey.certificate?.trim() ? t("terminal.auth.certificate") : selectedKey.type}
                                                        </div>
                                                    </div>
                                                </>
                                            ) : (
                                                <span className="text-sm text-muted-foreground">{t("hostForm.auth.selectKey")}</span>
                                            )}
                                            <ChevronDown size={16} className="text-muted-foreground shrink-0 ml-auto" />
                                        </button>
                                    </PopoverTrigger>
                                    <PopoverContent className="p-1" align="start" style={{ width: 'var(--radix-popover-trigger-width)' }}>
                                        <div className="max-h-60 overflow-y-auto">
                                            {selectableKeys.map((key) => (
                                                <button
                                                    key={key.id}
                                                    className={cn(
                                                        "w-full flex items-center gap-3 px-3 py-2 rounded-md transition-colors text-left",
                                                        authKeyId === key.id
                                                            ? "bg-primary/10 text-primary"
                                                            : "hover:bg-secondary/80"
                                                    )}
                                                    onClick={() => {
                                                        setAuthKeyId(key.id);
                                                        setAuthMethod(key.certificate?.trim() ? 'certificate' : 'key');
                                                        setAuthPassphrase(key.passphrase || '');
                                                        setKeyDropdownOpen(false);
                                                    }}
                                                >
                                                    <div className={cn(
                                                        "h-7 w-7 rounded-md flex items-center justify-center shrink-0",
                                                        key.certificate?.trim()
                                                            ? "bg-emerald-500/20 text-emerald-500"
                                                            : "bg-primary/20 text-primary"
                                                    )}>
                                                        {key.certificate?.trim()
                                                            ? <BadgeCheck size={12} />
                                                            : <Key size={12} />}
                                                    </div>
                                                    <div className="flex-1 min-w-0">
                                                        <div className="text-sm font-medium truncate">{key.label}</div>
                                                        <div className="text-xs text-muted-foreground">
                                                            {key.certificate?.trim() ? t("terminal.auth.certificate") : key.type}
                                                        </div>
                                                    </div>
                                                </button>
                                            ))}
                                        </div>
                                    </PopoverContent>
                                </Popover>
                            )}
                        </div>

                        <div className="space-y-2">
                            <Label htmlFor="auth-passphrase">{t("terminal.auth.passphrase")}</Label>
                            <div className="relative">
                                <Input
                                    id="auth-passphrase"
                                    type={showAuthPassphrase ? 'text' : 'password'}
                                    value={authPassphrase}
                                    onChange={(e) => setAuthPassphrase(e.target.value)}
                                    placeholder={t("terminal.auth.passphrase.placeholder")}
                                    className="pr-10"
                                    disabled={!selectedKey}
                                    onKeyDown={handleKeyDown}
                                />
                                <button
                                    type="button"
                                    className="absolute right-3 top-1/2 -translate-y-1/2 text-muted-foreground hover:text-foreground disabled:opacity-50"
                                    onClick={() => setShowAuthPassphrase(!showAuthPassphrase)}
                                    disabled={!selectedKey}
                                >
                                    {showAuthPassphrase ? <EyeOff size={16} /> : <Eye size={16} />}
                                </button>
                            </div>
                        </div>
                    </>
                )}
            </div>

            <div className="flex items-center justify-between pt-2">
                <Button variant="secondary" onClick={onCancel}>
                    {t("common.close")}
                </Button>
                <Dropdown open={submitOptionsOpen} onOpenChange={setSubmitOptionsOpen}>
                    <div className="flex items-center rounded-md bg-primary text-primary-foreground">
                        <Button
                            disabled={!isValid}
                            onClick={handleContinue}
                            className="rounded-r-none bg-transparent hover:bg-white/10 shadow-none"
                        >
                            {t("common.continue")}
                        </Button>
                        <DropdownTrigger asChild>
                            <Button
                                disabled={!isValid}
                                aria-label={t("terminal.auth.continueSave")}
                                aria-haspopup="menu"
                                aria-expanded={submitOptionsOpen}
                                className="px-2 rounded-l-none bg-transparent hover:bg-white/10 border-l border-primary-foreground/20 shadow-none"
                            >
                                <ChevronDown size={14} />
                            </Button>
                        </DropdownTrigger>
                    </div>
                    <DropdownContent className="w-44 p-1 z-50" align="end">
                        <button
                            className="w-full px-3 py-2 text-sm text-left hover:bg-secondary rounded-md"
                            onClick={onSubmit}
                            disabled={!isValid}
                        >
                            {t("terminal.auth.continueSave")}
                        </button>
                    </DropdownContent>
                </Dropdown>
            </div>
        </>
    );
};

export default TerminalAuthDialog;
