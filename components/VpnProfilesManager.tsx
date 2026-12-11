import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  FileCode2,
  FileKey2,
  FileUp,
  FolderOpen,
  Info,
  Layers,
  Loader2,
  Pencil,
  PlugZap,
  Plus,
  Power,
  Shield,
  ShieldCheck,
  Trash2,
  X,
} from "lucide-react";
import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useI18n } from "../application/i18n/I18nProvider";
import { useVpnTunnels } from "../application/state/useVpnTunnels";
import {
  composeOvpnContent,
  DEFAULT_VPN_IDLE_TIMEOUT_SEC,
  formatVpnProfileEndpoint,
  getVpnProfileAuthBadges,
  removeVpnProfileReferences,
  splitOvpnContent,
  stripOvpnExternalDirective,
  validateOpenVpnConfig,
  type OvpnSplitParts,
  type OvpnTlsKeyMode,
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
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "./ui/select";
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

type CertSlotKey = "ca" | "cert" | "key" | "tlsKey" | "extraCerts";

const EMPTY_SPLIT_PARTS: OvpnSplitParts = {
  configBody: "",
  ca: "",
  cert: "",
  key: "",
  tlsKeyMode: "none",
  tlsKey: "",
  keyDirection: null,
  extraCerts: "",
};

interface CertKeySlotProps {
  label: string;
  tagHint: string;
  value: string;
  required?: boolean;
  missingFilePath?: string;
  expanded: boolean;
  onToggleExpand: () => void;
  onChange: (value: string) => void;
  onLoadFile: () => void;
  onClear: () => void;
  placeholder: string;
  extraControls?: React.ReactNode;
  disabled?: boolean;
}

const CertKeySlot: React.FC<CertKeySlotProps> = ({
  label,
  tagHint,
  value,
  required = false,
  missingFilePath,
  expanded,
  onToggleExpand,
  onChange,
  onLoadFile,
  onClear,
  placeholder,
  extraControls,
  disabled = false,
}) => {
  const { t } = useI18n();
  const hasValue = value.trim().length > 0;
  const canClear = hasValue || Boolean(missingFilePath);

  return (
    <div className="px-3 py-2.5 space-y-2">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <FileKey2 size={13} className="shrink-0 text-muted-foreground" />
          <span className="text-xs font-medium truncate">{label}</span>
          <span className="text-[10px] font-mono text-muted-foreground/80 hidden sm:inline">
            {tagHint}
          </span>
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {!disabled && (
            <>
              {hasValue ? (
                <Badge
                  variant="outline"
                  className="h-5 px-1.5 text-[10px] border-emerald-500/40 bg-emerald-500/10 text-emerald-600 dark:text-emerald-400"
                >
                  {t("vpn.editor.statusLoaded")}
                </Badge>
              ) : missingFilePath ? (
                <Badge
                  variant="outline"
                  className="h-5 px-1.5 text-[10px] max-w-[140px] truncate border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-300"
                  title={missingFilePath}
                >
                  {t("vpn.editor.statusMissingFile", { file: missingFilePath })}
                </Badge>
              ) : required ? (
                <Badge
                  variant="outline"
                  className="h-5 px-1.5 text-[10px] border-destructive/40 bg-destructive/10 text-destructive"
                >
                  {t("vpn.editor.statusRequired")}
                </Badge>
              ) : (
                <Badge variant="secondary" className="h-5 px-1.5 text-[10px] text-muted-foreground">
                  {t("common.optional")}
                </Badge>
              )}

              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="h-6 w-6 text-muted-foreground hover:text-foreground"
                title={t("vpn.editor.loadFile")}
                onClick={onLoadFile}
              >
                <FolderOpen size={13} />
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="h-6 w-6 text-muted-foreground hover:text-foreground"
                title={t("common.edit")}
                onClick={onToggleExpand}
              >
                {expanded ? <ChevronUp size={13} /> : <ChevronDown size={13} />}
              </Button>
              {canClear && (
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  className="h-6 w-6 text-muted-foreground hover:text-destructive"
                  title={t("vpn.editor.clearField")}
                  onClick={onClear}
                >
                  <X size={13} />
                </Button>
              )}
            </>
          )}
        </div>
      </div>

      {extraControls}

      {!disabled && expanded && (
        <Textarea
          value={value}
          onChange={(e) => onChange(e.target.value)}
          placeholder={placeholder}
          className="font-mono text-[11px] leading-relaxed min-h-[112px] bg-background"
          spellCheck={false}
        />
      )}
    </div>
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
    cancelVpnTestConnection,
    importOvpnFile,
    pickVpnKeyFile,
  } = useVpnTunnels();

  const [search, setSearch] = useState("");
  const [editingProfile, setEditingProfile] = useState<VpnProfile | null>(null);
  const [isNewProfile, setIsNewProfile] = useState(false);
  const [editorMode, setEditorMode] = useState<"split" | "raw">("split");
  const [splitParts, setSplitParts] = useState<OvpnSplitParts>(EMPTY_SPLIT_PARTS);
  const [expandedSlots, setExpandedSlots] = useState<Partial<Record<CertSlotKey, boolean>>>({});
  const [deleteTarget, setDeleteTarget] = useState<VpnProfile | null>(null);
  const [busyProfileId, setBusyProfileId] = useState<string | null>(null);
  const [testingEditor, setTestingEditor] = useState(false);
  const activeTestIdRef = useRef<string | null>(null);
  const [testResult, setTestResult] = useState<{
    ok: boolean;
    message: string;
  } | null>(null);
  const [importNotes, setImportNotes] = useState<{
    inlined: string[];
    missing: string[];
  } | null>(null);

  const cancelActiveEditorTest = useCallback(() => {
    const activeId = activeTestIdRef.current;
    if (!activeId) return;
    activeTestIdRef.current = null;
    setTestingEditor(false);
    void cancelVpnTestConnection(activeId);
  }, [cancelVpnTestConnection]);

  // Cancel any in-flight test connection and clear stale results whenever
  // the edited OpenVPN config changes or the editor drawer closes.
  const editorTestSignature = editingProfile
    ? JSON.stringify([
        editingProfile.id,
        editingProfile.openvpn?.ovpnContent || "",
        editingProfile.openvpn?.username || "",
        editingProfile.openvpn?.password || "",
        editingProfile.openvpn?.privateKeyPassphrase || "",
      ])
    : null;

  useEffect(() => {
    cancelActiveEditorTest();
    setTestResult(null);
  }, [editorTestSignature, cancelActiveEditorTest]);

  useEffect(
    () => () => {
      const activeId = activeTestIdRef.current;
      if (activeId) {
        activeTestIdRef.current = null;
        void cancelVpnTestConnection(activeId);
      }
    },
    [cancelVpnTestConnection],
  );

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

  const applySplitParts = (nextParts: OvpnSplitParts) => {
    setSplitParts(nextParts);
    const composed = composeOvpnContent(nextParts);
    setEditingProfile((prev) =>
      prev
        ? {
            ...prev,
            openvpn: {
              ...prev.openvpn,
              ovpnContent: composed,
            },
          }
        : prev,
    );
  };

  const handleSwitchEditorMode = (nextMode: "split" | "raw") => {
    if (nextMode === editorMode) return;
    if (nextMode === "split") {
      setSplitParts(splitOvpnContent(editingProfile?.openvpn?.ovpnContent || ""));
    }
    setEditorMode(nextMode);
  };

  const toggleSlotExpanded = (slot: CertSlotKey) => {
    setExpandedSlots((prev) => ({ ...prev, [slot]: !prev[slot] }));
  };

  const handleConfigBodyChange = (nextBody: string) => {
    // If a user pastes a unified `.ovpn` containing inline cert/key blocks into
    // Config Directives, automatically extract them into the cert/key slots.
    if (/<\/(ca|cert|key|tls-auth|tls-crypt|extra-certs)>/i.test(nextBody)) {
      const pasted = splitOvpnContent(nextBody);
      applySplitParts({
        configBody: pasted.configBody,
        ca: pasted.ca || splitParts.ca,
        cert: pasted.cert || splitParts.cert,
        key: pasted.key || splitParts.key,
        extraCerts: pasted.extraCerts || splitParts.extraCerts,
        tlsKeyMode: pasted.tlsKey
          ? pasted.tlsKeyMode
          : pasted.tlsKeyMode !== "none" && !splitParts.tlsKey
            ? pasted.tlsKeyMode
            : splitParts.tlsKeyMode,
        tlsKey: pasted.tlsKey || splitParts.tlsKey,
        keyDirection:
          pasted.keyDirection !== null ? pasted.keyDirection : splitParts.keyDirection,
      });
      return;
    }
    applySplitParts({ ...splitParts, configBody: nextBody });
  };

  const handleLoadSlotFile = async (slot: CertSlotKey, pickerTitle: string) => {
    const res = await pickVpnKeyFile(pickerTitle);
    if (res.canceled) return;
    if (res.error || res.content === undefined) {
      toast.error(res.error || t("vpn.importFailed"));
      return;
    }
    const content = res.content.trim();
    if (slot === "tlsKey") {
      applySplitParts({
        ...splitParts,
        tlsKeyMode: splitParts.tlsKeyMode === "none" ? "tls-auth" : splitParts.tlsKeyMode,
        tlsKey: content,
      });
    } else {
      applySplitParts({
        ...splitParts,
        [slot]: content,
      });
    }
    toast.success(t("vpn.editor.loadedFileToast", { file: res.fileName || pickerTitle }));
  };

  const handleClearSlot = (slot: CertSlotKey) => {
    if (slot === "tlsKey") {
      applySplitParts({
        ...splitParts,
        configBody: stripOvpnExternalDirective(splitParts.configBody, [
          "tls-auth",
          "tls-crypt",
          "key-direction",
        ]),
        tlsKey: "",
      });
      return;
    }
    const directive = slot === "extraCerts" ? "extra-certs" : slot;
    applySplitParts({
      ...splitParts,
      configBody: stripOvpnExternalDirective(splitParts.configBody, directive),
      [slot]: "",
    });
  };

  const handleTlsKeyModeChange = (nextMode: OvpnTlsKeyMode) => {
    if (nextMode === "none") {
      applySplitParts({
        ...splitParts,
        configBody: stripOvpnExternalDirective(splitParts.configBody, [
          "tls-auth",
          "tls-crypt",
          "key-direction",
        ]),
        tlsKeyMode: "none",
      });
      return;
    }
    if (splitParts.tlsKeyMode === "none" && !splitParts.tlsKey.trim()) {
      setExpandedSlots((prev) => ({ ...prev, tlsKey: true }));
    }
    applySplitParts({
      ...splitParts,
      tlsKeyMode: nextMode,
    });
  };

  const openNewEditor = (prefill?: Partial<VpnProfile>) => {
    const base = createDraftVpnProfile();
    const initialOvpn = prefill?.openvpn?.ovpnContent || base.openvpn?.ovpnContent || "";
    setEditingProfile({
      ...base,
      ...prefill,
      openvpn: {
        ...base.openvpn!,
        ...(prefill?.openvpn || {}),
      },
    });
    setSplitParts(splitOvpnContent(initialOvpn));
    setEditorMode("split");
    setExpandedSlots({});
    setIsNewProfile(true);
    setTestResult(null);
  };

  const openEditEditor = (profile: VpnProfile) => {
    const ovpnContent = profile.openvpn?.ovpnContent || "";
    setEditingProfile({
      ...profile,
      openvpn: {
        ovpnContent,
        username: profile.openvpn?.username,
        password: profile.openvpn?.password,
        privateKeyPassphrase: profile.openvpn?.privateKeyPassphrase,
        dnsServers: profile.openvpn?.dnsServers,
        idleTimeoutSec:
          profile.openvpn?.idleTimeoutSec ?? DEFAULT_VPN_IDLE_TIMEOUT_SEC,
      },
    });
    setSplitParts(splitOvpnContent(ovpnContent));
    setEditorMode("split");
    setExpandedSlots({});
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
      setSplitParts(splitOvpnContent(res.ovpnContent));
      setExpandedSlots({});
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

  const missingFileByDirective = useMemo(() => {
    const map: Record<string, string> = {};
    for (const ref of editorValidation?.parsed.externalFiles || []) {
      if (!map[ref.directive]) {
        map[ref.directive] = ref.filePath;
      }
    }
    return map;
  }, [editorValidation]);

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
    cancelActiveEditorTest();
    const testId = crypto.randomUUID();
    activeTestIdRef.current = testId;
    setTestingEditor(true);
    setTestResult(null);
    try {
      const res = await testVpnConnection(editingProfile, testId);
      if (activeTestIdRef.current !== testId || res.canceled) return;
      if (res.ok) {
        setTestResult({
          ok: true,
          message: res.alreadyConnected
            ? t("vpn.testAlreadyConnected", {
                ip: res.assignedIp || "OK",
                cipher: res.cipher || "OpenVPN",
              })
            : t("vpn.testSuccess", {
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
      if (activeTestIdRef.current === testId) {
        activeTestIdRef.current = null;
        setTestingEditor(false);
      }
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
              const endpoint =
                isConnected && status?.remoteEndpoint
                  ? status.remoteEndpoint
                  : formatVpnProfileEndpoint(profile);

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
        width="w-[460px]"
        resizable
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

              <div className="space-y-2.5">
                <div className="flex items-center justify-between gap-2">
                  <div className="inline-flex items-center rounded-md border border-border/70 bg-secondary/40 p-0.5">
                    <button
                      type="button"
                      onClick={() => handleSwitchEditorMode("split")}
                      className={cn(
                        "inline-flex items-center gap-1.5 rounded px-2.5 py-1 text-xs font-medium transition-colors cursor-pointer",
                        editorMode === "split"
                          ? "bg-background text-foreground shadow-sm"
                          : "text-muted-foreground hover:text-foreground",
                      )}
                    >
                      <Layers size={12} />
                      {t("vpn.editor.modeSplit")}
                    </button>
                    <button
                      type="button"
                      onClick={() => handleSwitchEditorMode("raw")}
                      className={cn(
                        "inline-flex items-center gap-1.5 rounded px-2.5 py-1 text-xs font-medium transition-colors cursor-pointer",
                        editorMode === "raw"
                          ? "bg-background text-foreground shadow-sm"
                          : "text-muted-foreground hover:text-foreground",
                      )}
                    >
                      <FileCode2 size={12} />
                      {t("vpn.editor.modeRaw")}
                    </button>
                  </div>

                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    className="h-7 text-xs shrink-0"
                    onClick={() => void handleImportOvpn(true)}
                  >
                    <FileUp size={12} className="mr-1.5" />
                    {t("vpn.importOvpn")}
                  </Button>
                </div>

                {editorMode === "split" ? (
                  <div className="space-y-3">
                    <div className="space-y-1.5">
                      <label className="text-xs font-medium">
                        {t("vpn.editor.configDirectives")}
                      </label>
                      <Textarea
                        value={splitParts.configBody}
                        onChange={(e) => handleConfigBodyChange(e.target.value)}
                        placeholder={t("vpn.editor.configDirectivesPlaceholder")}
                        className="font-mono text-xs leading-relaxed min-h-[148px]"
                        spellCheck={false}
                      />
                    </div>

                    <div className="space-y-1.5">
                      <label className="text-xs font-medium">
                        {t("vpn.editor.certsAndKeys")}
                      </label>
                      <div className="rounded-lg border border-border/70 divide-y divide-border/60 bg-secondary/20">
                        <CertKeySlot
                          label={t("vpn.editor.caCert")}
                          tagHint="<ca>"
                          value={splitParts.ca}
                          required
                          missingFilePath={missingFileByDirective["ca"]}
                          expanded={Boolean(expandedSlots.ca)}
                          onToggleExpand={() => toggleSlotExpanded("ca")}
                          onChange={(ca) => applySplitParts({ ...splitParts, ca })}
                          onLoadFile={() => void handleLoadSlotFile("ca", t("vpn.editor.caCert"))}
                          onClear={() => handleClearSlot("ca")}
                          placeholder={"-----BEGIN CERTIFICATE-----\n...\n-----END CERTIFICATE-----"}
                        />

                        <CertKeySlot
                          label={t("vpn.editor.clientCert")}
                          tagHint="<cert>"
                          value={splitParts.cert}
                          missingFilePath={missingFileByDirective["cert"]}
                          expanded={Boolean(expandedSlots.cert)}
                          onToggleExpand={() => toggleSlotExpanded("cert")}
                          onChange={(cert) => applySplitParts({ ...splitParts, cert })}
                          onLoadFile={() =>
                            void handleLoadSlotFile("cert", t("vpn.editor.clientCert"))
                          }
                          onClear={() => handleClearSlot("cert")}
                          placeholder={"-----BEGIN CERTIFICATE-----\n...\n-----END CERTIFICATE-----"}
                        />

                        <CertKeySlot
                          label={t("vpn.editor.clientKey")}
                          tagHint="<key>"
                          value={splitParts.key}
                          missingFilePath={missingFileByDirective["key"]}
                          expanded={Boolean(expandedSlots.key)}
                          onToggleExpand={() => toggleSlotExpanded("key")}
                          onChange={(key) => applySplitParts({ ...splitParts, key })}
                          onLoadFile={() =>
                            void handleLoadSlotFile("key", t("vpn.editor.clientKey"))
                          }
                          onClear={() => handleClearSlot("key")}
                          placeholder={"-----BEGIN PRIVATE KEY-----\n...\n-----END PRIVATE KEY-----"}
                        />

                        <CertKeySlot
                          label={t("vpn.editor.tlsKey")}
                          tagHint={
                            splitParts.tlsKeyMode === "none"
                              ? "tls-auth / tls-crypt"
                              : `<${splitParts.tlsKeyMode}>`
                          }
                          value={splitParts.tlsKey}
                          missingFilePath={
                            missingFileByDirective["tls-auth"] ||
                            missingFileByDirective["tls-crypt"]
                          }
                          disabled={splitParts.tlsKeyMode === "none"}
                          expanded={Boolean(expandedSlots.tlsKey)}
                          onToggleExpand={() => toggleSlotExpanded("tlsKey")}
                          onChange={(tlsKey) => applySplitParts({ ...splitParts, tlsKey })}
                          onLoadFile={() =>
                            void handleLoadSlotFile("tlsKey", t("vpn.editor.tlsKey"))
                          }
                          onClear={() => handleClearSlot("tlsKey")}
                          placeholder={
                            "-----BEGIN OpenVPN Static key V1-----\n...\n-----END OpenVPN Static key V1-----"
                          }
                          extraControls={
                            <div className="flex items-center gap-2 pt-0.5">
                              <Select
                                value={splitParts.tlsKeyMode}
                                onValueChange={(v) =>
                                  handleTlsKeyModeChange(v as OvpnTlsKeyMode)
                                }
                              >
                                <SelectTrigger className="h-7 text-xs flex-1">
                                  <SelectValue />
                                </SelectTrigger>
                                <SelectContent>
                                  <SelectItem value="none">
                                    {t("vpn.editor.tlsKeyModeNone")}
                                  </SelectItem>
                                  <SelectItem value="tls-auth">tls-auth</SelectItem>
                                  <SelectItem value="tls-crypt">tls-crypt</SelectItem>
                                </SelectContent>
                              </Select>

                              {splitParts.tlsKeyMode === "tls-auth" && (
                                <Select
                                  value={
                                    splitParts.keyDirection === 0
                                      ? "0"
                                      : splitParts.keyDirection === 1
                                        ? "1"
                                        : "bidirectional"
                                  }
                                  onValueChange={(v) =>
                                    applySplitParts({
                                      ...splitParts,
                                      keyDirection: v === "0" ? 0 : v === "1" ? 1 : null,
                                    })
                                  }
                                >
                                  <SelectTrigger className="h-7 text-xs w-[148px]">
                                    <SelectValue />
                                  </SelectTrigger>
                                  <SelectContent>
                                    <SelectItem value="1">
                                      {t("vpn.editor.keyDirection")}: 1
                                    </SelectItem>
                                    <SelectItem value="0">
                                      {t("vpn.editor.keyDirection")}: 0
                                    </SelectItem>
                                    <SelectItem value="bidirectional">
                                      {t("vpn.editor.keyDirectionBidirectional")}
                                    </SelectItem>
                                  </SelectContent>
                                </Select>
                              )}
                            </div>
                          }
                        />

                        {(splitParts.extraCerts.trim().length > 0 ||
                          Boolean(missingFileByDirective["extra-certs"])) && (
                          <CertKeySlot
                            label={t("vpn.editor.extraCerts")}
                            tagHint="<extra-certs>"
                            value={splitParts.extraCerts}
                            missingFilePath={missingFileByDirective["extra-certs"]}
                            expanded={Boolean(expandedSlots.extraCerts)}
                            onToggleExpand={() => toggleSlotExpanded("extraCerts")}
                            onChange={(extraCerts) =>
                              applySplitParts({ ...splitParts, extraCerts })
                            }
                            onLoadFile={() =>
                              void handleLoadSlotFile(
                                "extraCerts",
                                t("vpn.editor.extraCerts"),
                              )
                            }
                            onClear={() => handleClearSlot("extraCerts")}
                            placeholder={"-----BEGIN CERTIFICATE-----\n...\n-----END CERTIFICATE-----"}
                          />
                        )}
                      </div>
                    </div>
                  </div>
                ) : (
                  <div className="space-y-1.5">
                    <label className="text-xs font-medium">
                      {t("vpn.editor.ovpnConfig")}
                    </label>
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
                      className="font-mono text-xs leading-relaxed min-h-[260px]"
                      spellCheck={false}
                    />
                  </div>
                )}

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

                {editorValidation?.valid &&
                  editorValidation.parsed.remotes.length > 0 &&
                  editorValidation.parsed.remotes.every((r) => r.proto === "tcp") && (
                    <div className="rounded-md bg-sky-500/10 border border-sky-500/25 p-2 text-xs text-sky-700 dark:text-sky-300 flex items-start gap-2">
                      <Info size={14} className="shrink-0 mt-0.5" />
                      <span>{t("vpn.editor.tcpTip")}</span>
                    </div>
                  )}
              </div>

              <div className="grid grid-cols-2 gap-3 items-end">
                <div className="space-y-1.5 min-w-0">
                  <label className="block text-xs font-medium truncate">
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
                <div className="space-y-1.5 min-w-0">
                  <label className="block text-xs font-medium truncate">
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

              <div className="grid grid-cols-2 gap-3 items-end">
                <div className="space-y-1.5 min-w-0">
                  <label
                    className="block text-xs font-medium truncate"
                    title={`${t("vpn.editor.keyPassphrase")} (${t("common.optional")})`}
                  >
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
                <div className="space-y-1.5 min-w-0">
                  <label className="block text-xs font-medium truncate">
                    {t("vpn.editor.idleTimeout")}
                  </label>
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
