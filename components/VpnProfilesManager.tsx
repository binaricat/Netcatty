import {
  AlertTriangle,
  CheckCircle2,
  FileUp,
  Loader2,
  Pencil,
  PlugZap,
  Plus,
  Power,
  Shield,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import React, { useMemo, useState } from "react";
import { useI18n } from "../application/i18n/I18nProvider";
import { useVpnTunnels } from "../application/state/useVpnTunnels";
import {
  DEFAULT_VPN_IDLE_TIMEOUT_SEC,
  formatVpnProfileEndpoint,
  getVpnProfileAuthBadges,
  removeVpnProfileReferences,
  validateOpenVpnConfig,
} from "../domain/vpn";
import { sortByVaultOrder } from "../domain/vaultOrder";
import { cn } from "../lib/utils";
import type { GroupConfig, Host, VpnProfile, VpnTunnelStatus } from "../types";
import {
  AsidePanel,
  AsidePanelContent,
  AsidePanelFooter,
} from "./ui/aside-panel";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "./ui/dialog";
import { Input } from "./ui/input";
import { Textarea } from "./ui/textarea";
import { toast } from "./ui/toast";
import { VaultEntityIcon } from "./vault/VaultEntityIcon";
import {
  VaultHeaderSearch,
  VaultPageHeader,
  vaultHeaderSecondaryButtonClass,
} from "./vault/VaultPageHeader";

interface VpnProfilesManagerProps {
  vpnProfiles: VpnProfile[];
  hosts: Host[];
  groupConfigs: GroupConfig[];
  onUpdateVpnProfiles: (profiles: VpnProfile[]) => void;
  onUpdateHosts: (hosts: Host[]) => void;
  onUpdateGroupConfigs: (configs: GroupConfig[]) => void;
}

const createDraftVpnProfile = (): VpnProfile => {
  const now = Date.now();
  return {
    id: crypto.randomUUID(),
    label: "",
    protocol: "openvpn",
    openvpn: {
      ovpnContent: "",
      idleTimeoutSec: DEFAULT_VPN_IDLE_TIMEOUT_SEC,
    },
    createdAt: now,
    updatedAt: now,
  };
};

const getVpnUsageCount = (
  profileId: string,
  hosts: Host[],
  groupConfigs: GroupConfig[],
): number =>
  hosts.filter((h) => h.vpnProfileId === profileId).length +
  groupConfigs.filter((g) => g.vpnProfileId === profileId).length;

const formatBytes = (bytes: number): string => {
  if (!bytes || bytes < 1024) return `${bytes || 0} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
};

const StatusPill: React.FC<{ status?: VpnTunnelStatus }> = ({ status }) => {
  const { t } = useI18n();
  const state = status?.state || "disconnected";
  if (state === "connected") {
    return (
      <Badge
        variant="outline"
        className="gap-1.5 border-emerald-500/40 bg-emerald-500/10 text-emerald-600 dark:text-emerald-400"
      >
        <span className="h-1.5 w-1.5 rounded-full bg-emerald-500" />
        {t("vpn.status.connected")}
        {status?.assignedIp ? ` · ${status.assignedIp}` : ""}
      </Badge>
    );
  }
  if (state === "connecting") {
    return (
      <Badge
        variant="outline"
        className="gap-1.5 border-amber-500/40 bg-amber-500/10 text-amber-600 dark:text-amber-400"
      >
        <Loader2 size={11} className="animate-spin" />
        {t("vpn.status.connecting")}
      </Badge>
    );
  }
  if (state === "error") {
    return (
      <Badge
        variant="outline"
        className="gap-1.5 border-destructive/40 bg-destructive/10 text-destructive"
      >
        <AlertTriangle size={11} />
        {t("vpn.status.error")}
      </Badge>
    );
  }
  return (
    <Badge variant="secondary" className="text-muted-foreground">
      {t("vpn.status.disconnected")}
    </Badge>
  );
};

export const VpnProfilesManager: React.FC<VpnProfilesManagerProps> = ({
  vpnProfiles,
  hosts,
  groupConfigs,
  onUpdateVpnProfiles,
  onUpdateHosts,
  onUpdateGroupConfigs,
}) => {
  const { t } = useI18n();
  const {
    statusesByProfileId,
    connectVpn,
    disconnectVpn,
    testVpnConnection,
    importOvpnFile,
  } = useVpnTunnels();

  const [search, setSearch] = useState("");
  const [editingProfile, setEditingProfile] = useState<VpnProfile | null>(null);
  const [isNewProfile, setIsNewProfile] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<VpnProfile | null>(null);
  const [busyProfileId, setBusyProfileId] = useState<string | null>(null);
  const [testingEditor, setTestingEditor] = useState(false);
  const [testResult, setTestResult] = useState<{
    ok: boolean;
    message: string;
  } | null>(null);
  const [importNotes, setImportNotes] = useState<{
    inlined: string[];
    missing: string[];
  } | null>(null);

  const orderedProfiles = useMemo(
    () => sortByVaultOrder(vpnProfiles),
    [vpnProfiles],
  );

  const filteredProfiles = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return orderedProfiles;
    return orderedProfiles.filter((profile) => {
      const endpoint = formatVpnProfileEndpoint(profile).toLowerCase();
      return (
        profile.label.toLowerCase().includes(q) ||
        endpoint.includes(q) ||
        profile.protocol.toLowerCase().includes(q)
      );
    });
  }, [orderedProfiles, search]);

  const openNewEditor = (prefill?: Partial<VpnProfile>) => {
    const base = createDraftVpnProfile();
    setEditingProfile({
      ...base,
      ...prefill,
      openvpn: {
        ...base.openvpn!,
        ...(prefill?.openvpn || {}),
      },
    });
    setIsNewProfile(true);
    setTestResult(null);
  };

  const openEditEditor = (profile: VpnProfile) => {
    setEditingProfile({
      ...profile,
      openvpn: {
        ovpnContent: profile.openvpn?.ovpnContent || "",
        username: profile.openvpn?.username,
        password: profile.openvpn?.password,
        privateKeyPassphrase: profile.openvpn?.privateKeyPassphrase,
        dnsServers: profile.openvpn?.dnsServers,
        idleTimeoutSec:
          profile.openvpn?.idleTimeoutSec ?? DEFAULT_VPN_IDLE_TIMEOUT_SEC,
      },
    });
    setIsNewProfile(false);
    setTestResult(null);
    setImportNotes(null);
  };

  const handleImportOvpn = async (intoExistingDraft: boolean) => {
    const res = await importOvpnFile();
    if (res.canceled) return;
    if (res.error || !res.ovpnContent) {
      toast.error(res.error || t("vpn.importFailed"));
      return;
    }

    const inlined = (res.inlinedFiles || []).map((f) => f.filePath);
    const missing = (res.missingFiles || []).map((f) => `${f.directive}: ${f.filePath}`);
    setImportNotes({ inlined, missing });

    if (intoExistingDraft && editingProfile) {
      setEditingProfile({
        ...editingProfile,
        label: editingProfile.label.trim() ? editingProfile.label : (res.label || "OpenVPN"),
        openvpn: {
          ...editingProfile.openvpn,
          ovpnContent: res.ovpnContent,
        },
      });
    } else {
      openNewEditor({
        label: res.label || "OpenVPN",
        openvpn: {
          ovpnContent: res.ovpnContent,
          idleTimeoutSec: DEFAULT_VPN_IDLE_TIMEOUT_SEC,
        },
      });
    }

    if (missing.length > 0) {
      toast.warning(t("vpn.importMissingFiles", { count: missing.length }));
    } else if (inlined.length > 0) {
      toast.success(t("vpn.importBundledFiles", { count: inlined.length }));
    } else {
      toast.success(t("vpn.importSuccess"));
    }
  };

  const editorValidation = useMemo(() => {
    if (!editingProfile?.openvpn) return null;
    return validateOpenVpnConfig(editingProfile.openvpn);
  }, [editingProfile]);

  const handleSaveProfile = () => {
    if (!editingProfile) return;
    const label = editingProfile.label.trim();
    if (!label) {
      toast.error(t("vpn.validation.labelRequired"));
      return;
    }
    const validation = validateOpenVpnConfig(editingProfile.openvpn);
    if (!validation.valid) {
      toast.error(validation.errors[0] || t("vpn.validation.invalidConfig"));
      return;
    }

    const saved: VpnProfile = {
      ...editingProfile,
      label,
      updatedAt: Date.now(),
      openvpn: {
        ovpnContent: editingProfile.openvpn?.ovpnContent || "",
        ...(editingProfile.openvpn?.username?.trim()
          ? { username: editingProfile.openvpn.username.trim() }
          : {}),
        ...(editingProfile.openvpn?.password
          ? { password: editingProfile.openvpn.password }
          : {}),
        ...(editingProfile.openvpn?.privateKeyPassphrase
          ? { privateKeyPassphrase: editingProfile.openvpn.privateKeyPassphrase }
          : {}),
        idleTimeoutSec:
          typeof editingProfile.openvpn?.idleTimeoutSec === "number" &&
          Number.isFinite(editingProfile.openvpn.idleTimeoutSec) &&
          editingProfile.openvpn.idleTimeoutSec >= 0
            ? Math.floor(editingProfile.openvpn.idleTimeoutSec)
            : DEFAULT_VPN_IDLE_TIMEOUT_SEC,
      },
    };

    const exists = vpnProfiles.some((p) => p.id === saved.id);
    const next = exists
      ? vpnProfiles.map((p) => (p.id === saved.id ? saved : p))
      : [...vpnProfiles, saved];
    onUpdateVpnProfiles(next);
    setEditingProfile(null);
    setImportNotes(null);
    toast.success(t(exists ? "vpn.updated" : "vpn.created"));
  };

  const handleConfirmDelete = async () => {
    if (!deleteTarget) return;
    const targetId = deleteTarget.id;
    setDeleteTarget(null);
    await disconnectVpn(targetId);
    const nextProfiles = vpnProfiles.filter((p) => p.id !== targetId);
    const cleaned = removeVpnProfileReferences(targetId, { hosts, groupConfigs });
    onUpdateVpnProfiles(nextProfiles);
    onUpdateHosts(cleaned.hosts);
    onUpdateGroupConfigs(cleaned.groupConfigs);
    toast.success(t("vpn.deleted"));
  };

  const handleToggleConnect = async (profile: VpnProfile) => {
    const status = statusesByProfileId[profile.id];
    const isActive = status?.state === "connected" || status?.state === "connecting";
    setBusyProfileId(profile.id);
    try {
      if (isActive) {
        await disconnectVpn(profile.id);
      } else {
        await connectVpn(profile);
        toast.success(t("vpn.connectedToast", { name: profile.label }));
      }
    } catch (err) {
      toast.error(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyProfileId(null);
    }
  };

  const handleTestEditor = async () => {
    if (!editingProfile) return;
    setTestingEditor(true);
    setTestResult(null);
    try {
      const res = await testVpnConnection(editingProfile);
      if (res.ok) {
        setTestResult({
          ok: true,
          message: t("vpn.testSuccess", {
            ip: res.assignedIp || "OK",
            cipher: res.cipher || "OpenVPN",
            ms: res.latencyMs ?? 0,
          }),
        });
      } else {
        setTestResult({
          ok: false,
          message: res.error || t("vpn.testFailed"),
        });
      }
    } finally {
      setTestingEditor(false);
    }
  };

  return (
    <div className="flex flex-col h-full min-h-0 bg-background">
      <VaultPageHeader dataSection="vpns">
        <div className="flex items-center gap-3 flex-1 min-w-0">
          <h1 className="text-base font-semibold tracking-tight shrink-0">
            {t("vpn.title")}
          </h1>
          <VaultHeaderSearch
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t("vpn.searchPlaceholder")}
            className="flex-1 max-w-sm"
          />
        </div>
        <div className="flex items-center gap-2 shrink-0">
          <Button
            variant="secondary"
            size="sm"
            className={vaultHeaderSecondaryButtonClass}
            onClick={() => void handleImportOvpn(false)}
          >
            <FileUp size={14} className="mr-1.5" />
            {t("vpn.importOvpn")}
          </Button>
          <Button size="sm" className="h-10" onClick={() => openNewEditor()}>
            <Plus size={14} className="mr-1.5" />
            {t("vpn.newProfile")}
          </Button>
        </div>
      </VaultPageHeader>

      <div className="flex-1 overflow-y-auto px-6 py-4">
        {filteredProfiles.length === 0 ? (
          <Card className="p-8 flex flex-col items-center justify-center text-center border-dashed gap-3 max-w-lg mx-auto mt-8">
            <div className="h-12 w-12 rounded-xl bg-primary/10 text-primary flex items-center justify-center">
              <Shield size={24} />
            </div>
            <div className="space-y-1">
              <h3 className="text-sm font-semibold">
                {vpnProfiles.length === 0 ? t("vpn.emptyTitle") : t("vpn.noMatchesTitle")}
              </h3>
              <p className="text-xs text-muted-foreground max-w-sm">
                {vpnProfiles.length === 0
                  ? t("vpn.emptyDescription")
                  : t("vpn.noMatchesDescription")}
              </p>
            </div>
            {vpnProfiles.length === 0 && (
              <div className="flex items-center gap-2 pt-2">
                <Button size="sm" onClick={() => void handleImportOvpn(false)}>
                  <FileUp size={14} className="mr-1.5" />
                  {t("vpn.importOvpn")}
                </Button>
                <Button variant="outline" size="sm" onClick={() => openNewEditor()}>
                  <Plus size={14} className="mr-1.5" />
                  {t("vpn.newProfile")}
                </Button>
              </div>
            )}
          </Card>
        ) : (
          <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-3">
            {filteredProfiles.map((profile) => {
              const status = statusesByProfileId[profile.id];
              const isConnected = status?.state === "connected";
              const isConnecting = status?.state === "connecting";
              const isBusy = busyProfileId === profile.id || isConnecting;
              const usageCount = getVpnUsageCount(profile.id, hosts, groupConfigs);
              const authBadges = getVpnProfileAuthBadges(profile);
              const endpoint = formatVpnProfileEndpoint(profile);

              return (
                <Card
                  key={profile.id}
                  className={cn(
                    "p-4 flex flex-col gap-3 border-border/70 transition-colors",
                    isConnected && "border-emerald-500/40 bg-emerald-500/[0.02]",
                  )}
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="flex items-center gap-2.5 min-w-0">
                      <VaultEntityIcon
                        className={
                          isConnected
                            ? "bg-emerald-500/15 text-emerald-600 dark:text-emerald-400"
                            : "bg-primary/10 text-primary"
                        }
                        icon={isConnected ? <ShieldCheck size={16} /> : <Shield size={16} />}
                      />
                      <div className="min-w-0">
                        <div className="text-sm font-semibold truncate">{profile.label}</div>
                        <div className="text-xs text-muted-foreground font-mono truncate">
                          {endpoint}
                        </div>
                      </div>
                    </div>
                    <StatusPill status={status} />
                  </div>

                  <div className="flex flex-wrap items-center gap-1.5">
                    <Badge variant="secondary" className="text-[11px]">
                      OpenVPN
                    </Badge>
                    {authBadges.map((b) => (
                      <Badge key={b} variant="outline" className="text-[11px]">
                        {b}
                      </Badge>
                    ))}
                    {usageCount > 0 && (
                      <Badge variant="outline" className="text-[11px] text-muted-foreground">
                        {t("vpn.usageCount", { count: usageCount })}
                      </Badge>
                    )}
                  </div>

                  {isConnected && status && (
                    <div className="rounded-md bg-secondary/40 px-2.5 py-1.5 text-[11px] text-muted-foreground flex flex-wrap items-center justify-between gap-2">
                      <span>
                        {status.cipher || "OpenVPN"} ·{" "}
                        {t("vpn.activeSessions", { count: status.activeSessions })}
                      </span>
                      <span className="font-mono">
                        ↓ {formatBytes(status.bytesIn)} / ↑ {formatBytes(status.bytesOut)}
                      </span>
                    </div>
                  )}

                  {status?.state === "error" && status.error && (
                    <div className="rounded-md bg-destructive/10 border border-destructive/20 px-2.5 py-1.5 text-xs text-destructive break-words">
                      {status.error}
                    </div>
                  )}

                  <div className="flex items-center justify-between pt-1 mt-auto border-t border-border/50">
                    <Button
                      size="sm"
                      variant={isConnected ? "outline" : "default"}
                      disabled={isBusy}
                      onClick={() => void handleToggleConnect(profile)}
                      className="h-8 text-xs"
                    >
                      {isBusy ? (
                        <Loader2 size={13} className="mr-1.5 animate-spin" />
                      ) : isConnected ? (
                        <Power size={13} className="mr-1.5" />
                      ) : (
                        <PlugZap size={13} className="mr-1.5" />
                      )}
                      {isConnected ? t("vpn.disconnect") : t("vpn.connect")}
                    </Button>

                    <div className="flex items-center gap-1">
                      <Button
                        size="icon"
                        variant="ghost"
                        className="h-8 w-8"
                        title={t("common.edit")}
                        onClick={() => openEditEditor(profile)}
                      >
                        <Pencil size={14} />
                      </Button>
                      <Button
                        size="icon"
                        variant="ghost"
                        className="h-8 w-8 text-muted-foreground hover:text-destructive"
                        title={t("common.delete")}
                        onClick={() => setDeleteTarget(profile)}
                      >
                        <Trash2 size={14} />
                      </Button>
                    </div>
                  </div>
                </Card>
              );
            })}
          </div>
        )}
      </div>

      {/* Create / Edit VPN Profile Drawer */}
      <AsidePanel
        open={Boolean(editingProfile)}
        onClose={() => {
          setEditingProfile(null);
          setImportNotes(null);
        }}
        title={isNewProfile ? t("vpn.editor.createTitle") : t("vpn.editor.editTitle")}
      >
        {editingProfile && (
          <>
            <AsidePanelContent className="space-y-4">
              <div className="space-y-1.5">
                <label className="text-xs font-medium">{t("vpn.editor.name")}</label>
                <Input
                  value={editingProfile.label}
                  onChange={(e) =>
                    setEditingProfile({ ...editingProfile, label: e.target.value })
                  }
                  placeholder={t("vpn.editor.namePlaceholder")}
                />
              </div>

              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <label className="text-xs font-medium">{t("vpn.editor.ovpnConfig")}</label>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    className="h-7 text-xs"
                    onClick={() => void handleImportOvpn(true)}
                  >
                    <FileUp size={12} className="mr-1.5" />
                    {t("vpn.importOvpn")}
                  </Button>
                </div>
                <Textarea
                  value={editingProfile.openvpn?.ovpnContent || ""}
                  onChange={(e) =>
                    setEditingProfile({
                      ...editingProfile,
                      openvpn: {
                        ...editingProfile.openvpn,
                        ovpnContent: e.target.value,
                      },
                    })
                  }
                  placeholder={t("vpn.editor.ovpnPlaceholder")}
                  className="font-mono text-xs min-h-[180px]"
                />

                {importNotes && importNotes.inlined.length > 0 && (
                  <div className="rounded-md bg-emerald-500/10 border border-emerald-500/30 p-2 text-xs text-emerald-700 dark:text-emerald-300 flex items-start gap-2">
                    <CheckCircle2 size={14} className="shrink-0 mt-0.5" />
                    <span>
                      {t("vpn.editor.bundledFilesList", {
                        files: importNotes.inlined.join(", "),
                      })}
                    </span>
                  </div>
                )}

                {editorValidation && editorValidation.errors.length > 0 && (
                  <div className="rounded-md bg-destructive/10 border border-destructive/30 p-2 text-xs text-destructive space-y-1">
                    {editorValidation.errors.map((err, i) => (
                      <div key={i}>{err}</div>
                    ))}
                  </div>
                )}

                {editorValidation && editorValidation.warnings.length > 0 && (
                  <div className="rounded-md bg-amber-500/10 border border-amber-500/30 p-2 text-xs text-amber-700 dark:text-amber-300 space-y-1">
                    {editorValidation.warnings.map((w, i) => (
                      <div key={i}>{w}</div>
                    ))}
                  </div>
                )}

                {editorValidation?.valid && editorValidation.parsed.remotes.length > 0 && (
                  <div className="rounded-md bg-secondary/50 p-2.5 text-xs space-y-1">
                    <div className="font-medium text-foreground">
                      {t("vpn.editor.parsedSummary")}
                    </div>
                    <div className="font-mono text-muted-foreground">
                      {editorValidation.parsed.remotes
                        .map((r) => `${r.proto.toUpperCase()} ${r.host}:${r.port}`)
                        .join(" · ")}
                    </div>
                  </div>
                )}
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div className="space-y-1.5">
                  <label className="text-xs font-medium">
                    {t("vpn.editor.username")}
                    {!editorValidation?.parsed.authUserPass && (
                      <span className="text-muted-foreground font-normal ml-1">
                        ({t("common.optional")})
                      </span>
                    )}
                  </label>
                  <Input
                    value={editingProfile.openvpn?.username || ""}
                    onChange={(e) =>
                      setEditingProfile({
                        ...editingProfile,
                        openvpn: {
                          ...editingProfile.openvpn!,
                          username: e.target.value,
                        },
                      })
                    }
                    autoComplete="off"
                  />
                </div>
                <div className="space-y-1.5">
                  <label className="text-xs font-medium">
                    {t("vpn.editor.password")}
                    {!editorValidation?.parsed.authUserPass && (
                      <span className="text-muted-foreground font-normal ml-1">
                        ({t("common.optional")})
                      </span>
                    )}
                  </label>
                  <Input
                    type="password"
                    value={editingProfile.openvpn?.password || ""}
                    onChange={(e) =>
                      setEditingProfile({
                        ...editingProfile,
                        openvpn: {
                          ...editingProfile.openvpn!,
                          password: e.target.value,
                        },
                      })
                    }
                    autoComplete="new-password"
                  />
                </div>
              </div>

              <div className="grid grid-cols-2 gap-3">
                <div className="space-y-1.5">
                  <label className="text-xs font-medium">
                    {t("vpn.editor.keyPassphrase")}{" "}
                    <span className="text-muted-foreground font-normal">
                      ({t("common.optional")})
                    </span>
                  </label>
                  <Input
                    type="password"
                    value={editingProfile.openvpn?.privateKeyPassphrase || ""}
                    onChange={(e) =>
                      setEditingProfile({
                        ...editingProfile,
                        openvpn: {
                          ...editingProfile.openvpn!,
                          privateKeyPassphrase: e.target.value,
                        },
                      })
                    }
                    autoComplete="new-password"
                  />
                </div>
                <div className="space-y-1.5">
                  <label className="text-xs font-medium">{t("vpn.editor.idleTimeout")}</label>
                  <Input
                    type="number"
                    min={0}
                    max={86400}
                    value={
                      editingProfile.openvpn?.idleTimeoutSec ?? DEFAULT_VPN_IDLE_TIMEOUT_SEC
                    }
                    onChange={(e) =>
                      setEditingProfile({
                        ...editingProfile,
                        openvpn: {
                          ...editingProfile.openvpn!,
                          idleTimeoutSec: Math.max(0, Number.parseInt(e.target.value || "0", 10) || 0),
                        },
                      })
                    }
                  />
                </div>
              </div>

              {testResult && (
                <div
                  className={cn(
                    "rounded-md border p-2.5 text-xs",
                    testResult.ok
                      ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-700 dark:text-emerald-300"
                      : "bg-destructive/10 border-destructive/30 text-destructive",
                  )}
                >
                  {testResult.message}
                </div>
              )}
            </AsidePanelContent>

            <AsidePanelFooter className="flex items-center justify-between gap-2">
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={testingEditor || !editorValidation?.valid}
                onClick={() => void handleTestEditor()}
              >
                {testingEditor && <Loader2 size={13} className="mr-1.5 animate-spin" />}
                {t("vpn.testConnection")}
              </Button>
              <div className="flex items-center gap-2">
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => setEditingProfile(null)}
                >
                  {t("common.cancel")}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  disabled={!editingProfile.label.trim() || !editorValidation?.valid}
                  onClick={handleSaveProfile}
                >
                  {t("common.save")}
                </Button>
              </div>
            </AsidePanelFooter>
          </>
        )}
      </AsidePanel>

      {/* Delete Confirmation Dialog */}
      <Dialog open={Boolean(deleteTarget)} onOpenChange={(open) => !open && setDeleteTarget(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t("vpn.deleteDialog.title")}</DialogTitle>
            <DialogDescription>
              {t("vpn.deleteDialog.description", { name: deleteTarget?.label || "" })}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setDeleteTarget(null)}>
              {t("common.cancel")}
            </Button>
            <Button variant="destructive" onClick={() => void handleConfirmDelete()}>
              {t("common.delete")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
};
