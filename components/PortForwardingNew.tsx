import {
  Check,
  ChevronDown,
  Globe,
  LayoutGrid,
  List as ListIcon,
  Loader2,
  Play,
  Server,
  Shuffle,
  Square,
  Zap,
} from "lucide-react";
import React, { useCallback, useMemo, useRef, useState } from "react";
import { useI18n } from "../application/i18n/I18nProvider";
import { usePortForwardingState } from "../application/state/usePortForwardingState";
import { STORAGE_KEY_PORT_FORWARDING_PANEL_WIDTH } from "../infrastructure/config/storageKeys";
import {
  GroupConfig,
  Host,
  KnownHost,
  ManagedSource,
  PortForwardingRule,
  PortForwardingType,
  ProxyProfile,
  SSHKey,
} from "../domain/models";
import { resolveGroupDefaults, applyGroupDefaults } from "../domain/groupConfig";
import {
  isPortForwardingRuleStartable,
  isPortForwardingRuleStoppable,
} from "../domain/portForwardingBulkActions";
import { isPortForwardingAutoReconnectEnabled } from "../domain/portForwardingReconnect";
import { materializeHostProxyProfile } from "../domain/proxyProfiles";
import { cn } from "../lib/utils";
import SelectHostPanel from "./SelectHostPanel";
import {
  AsidePanel,
  AsidePanelContent,
  AsidePanelFooter,
} from "./ui/aside-panel";
import { Button } from "./ui/button";
import { Dropdown, DropdownContent, DropdownTrigger } from "./ui/dropdown";
import { Tooltip, TooltipContent, TooltipTrigger } from "./ui/tooltip";
import { changedForwardFields } from "../domain/portForwardingLibrary";
import { usePortForwardingLibrary } from "../application/state/usePortForwardingLibrary";
import { ForwardMenus, OrganizationDialog, OrganizationFields, type OrganizationAction } from "./port-forwarding/ForwardOrganization";
import { ForwardGroupHeader, ForwardToolbar } from "./port-forwarding/ForwardSections";
import { toast } from "./ui/toast";
import {
  VaultHeaderSearch,
  VaultPageHeader,
  vaultHeaderSecondaryButtonClass,
} from "./vault/VaultPageHeader";
import { VaultDeleteConfirmDialog } from "./vault/VaultDeleteConfirmDialog";
import { useVaultItemReorder } from "./vault/vaultReorderDrag";

// Import components and utilities from port-forwarding module
import {
  EditPanel,
  generateRuleLabel as buildRuleLabel,
  getTypeMenuLabel,
  NewFormPanel,
  RuleCard,
  stopRuntimeTunnelBeforeDelete,
  WizardContent,
} from "./port-forwarding";

type WizardStep =
  | "type"
  | "local-config"
  | "remote-host-selection"
  | "remote-config"
  | "destination"
  | "host-selection"
  | "label";

interface PortForwardingProps {
  hosts: Host[];
  keys: SSHKey[];
  identities?: import('../domain/models').Identity[];
  customGroups: string[];
  knownHosts?: KnownHost[];
  managedSources?: ManagedSource[];
  groupConfigs?: GroupConfig[];
  proxyProfiles?: ProxyProfile[];
  onNewHost?: () => void;
  onSaveHost?: (host: Host) => void;
  onCreateGroup?: (groupPath: string) => void;
  terminalSettings?: { keepaliveInterval: number; keepaliveCountMax: number };
}

const PortForwarding: React.FC<PortForwardingProps> = ({
  hosts,
  keys,
  identities = [],
  customGroups: _customGroups,
  knownHosts = [],
  managedSources = [],
  groupConfigs = [],
  proxyProfiles = [],
  onNewHost: _onNewHost,
  onSaveHost,
  onCreateGroup: _onCreateGroup,
  terminalSettings,
}) => {
  const { t } = useI18n();
  const portForwardingPanelResizeProps = {
    resizable: true as const,
    persistWidthStorageKey: STORAGE_KEY_PORT_FORWARDING_PANEL_WIDTH,
    resizeAriaLabel: t("vault.panel.resizeWidth"),
  };
  const forwards = usePortForwardingState();
  const {
    rules,
    selectedRuleId,
    viewMode: storedViewMode,
    setSelectedRuleId,
    setViewMode,
    addRule,
    updateRule,
    deleteRule,
    duplicateRule,
    reorderRule,
    setRuleStatus,
    startTunnel,
    stopTunnel,
    startAllTunnels,
    stopAllTunnels,
    hasRuntimeTunnel,
    hasAnyRuntimeTunnel,
    stopSelectedTunnels,
    deleteRules,
    preferFormMode,
    setPreferFormMode,
  } = forwards;
  const viewMode = storedViewMode === "list" ? "list" : "grid";
  const library = usePortForwardingLibrary(forwards, hosts);
  const { filtered, matches, targets, selected, filters, hostById, sortMode } = library;
  const [action, setAction] = useState<OrganizationAction | null>(null);

  // Track connecting/stopping states
  const [pendingOperations, setPendingOperations] = useState<Set<string>>(
    new Set(),
  );
  const [bulkAction, setBulkAction] = useState<"start" | "stop" | "delete" | null>(null);
  const proxyProfileIdSet = useMemo(
    () => new Set(proxyProfiles.map((profile) => profile.id)),
    [proxyProfiles],
  );
  const ruleListRef = useRef<HTMLDivElement | null>(null);

  const ruleReorder = useVaultItemReorder({
    containerRef: ruleListRef,
    viewMode,
    dragType: "rule-id",
    targetAttribute: "data-rule-id",
    disabled: filtered || sortMode !== "manual" || selected.length > 0 || !!bulkAction,
    onReorder: (source, target, position) => {
      if (library.showGroups && rules.find(r => r.id === source)?.groupId !== rules.find(r => r.id === target)?.groupId) return;
      reorderRule(source, target, position);
    },
  });

  const resolveEffectiveHost = useCallback(
    (host: Host): Host => {
      const withGroupDefaults = host.group
        ? applyGroupDefaults(host, resolveGroupDefaults(host.group, groupConfigs, { validProxyProfileIds: proxyProfileIdSet }), { validProxyProfileIds: proxyProfileIdSet })
        : applyGroupDefaults(host, {}, { validProxyProfileIds: proxyProfileIdSet });
      return materializeHostProxyProfile(withGroupDefaults, proxyProfiles);
    },
    [groupConfigs, proxyProfileIdSet, proxyProfiles],
  );

  // Start a port forwarding tunnel
  const handleStartTunnel = useCallback(
    async (rule: PortForwardingRule) => {
      if (bulkAction) return;
      const _rawHost = hostById.get(rule.hostId);
      if (!_rawHost) {
        setRuleStatus(rule.id, "error", t("pf.error.hostNotFound"));
        toast.error(
          t("pf.error.hostNotFound"),
          t("pf.toast.titleWithLabel", { label: rule.label }),
        );
        return;
      }

      const _host = resolveEffectiveHost(_rawHost);
      const effectiveHosts = hosts.map((host) => resolveEffectiveHost(host));

      setPendingOperations((prev) => new Set([...prev, rule.id]));
      let errorShown = false;

      try {
        const result = await startTunnel(
          rule,
          _host,
          effectiveHosts,
          keys,
          identities,
          (status, error) => {
            // Show toast on error (only once)
            if (status === "error" && error && !errorShown) {
              errorShown = true;
              toast.error(
                error,
                t("pf.toast.titleWithLabel", { label: rule.label }),
              );
            }
          },
          isPortForwardingAutoReconnectEnabled(rule), // Enable reconnect for auto-reconnect rules (auto-start implies reconnect)
          terminalSettings,
          knownHosts,
        );
        // Show error from result only if not already shown
        if (!result.success && result.error && !errorShown) {
          errorShown = true;
          toast.error(
            result.error,
            t("pf.toast.titleWithLabel", { label: rule.label }),
          );
        }
      } finally {
        setPendingOperations((prev) => {
          const next = new Set(prev);
          next.delete(rule.id);
          return next;
        });
      }
    },
    [bulkAction, hostById, hosts, identities, keys, knownHosts, resolveEffectiveHost, setRuleStatus, startTunnel, t, terminalSettings],
  );

  // Stop a port forwarding tunnel
  const handleStopTunnel = useCallback(
    async (rule: PortForwardingRule) => {
      if (bulkAction) return;
      setPendingOperations((prev) => new Set([...prev, rule.id]));

      try {
        const result = await stopTunnel(rule.id);
        if (!result.success && result.error) {
          toast.error(
            result.error,
            t("pf.toast.titleWithLabel", { label: rule.label }),
          );
        }
      } finally {
        setPendingOperations((prev) => {
          const next = new Set(prev);
          next.delete(rule.id);
          return next;
        });
      }
    },
    [bulkAction, stopTunnel, t],
  );

  const canStart = (rule: PortForwardingRule) => isPortForwardingRuleStartable(rule, hasRuntimeTunnel(rule.id));
  const canStop = (rule: PortForwardingRule) => isPortForwardingRuleStoppable(rule, hasRuntimeTunnel(rule.id));
  const globalScope = !filtered && !selected.length;
  const startTitle = t(selected.length ? "pf.manage.startSelected" : filtered ? "pf.manage.startFiltered" : "pf.action.startAll");
  const stopTitle = t(selected.length ? "pf.manage.stopSelected" : filtered ? "pf.manage.stopFiltered" : "pf.action.stopAll");

  const handleStartAll = async (scope: PortForwardingRule[], title: string) => {
    const startableRules = scope.filter(canStart);
    if (bulkAction || !startableRules.length) return;
    setBulkAction("start");
    setPendingOperations((prev) => {
      const next = new Set(prev);
      for (const rule of startableRules) next.add(rule.id);
      return next;
    });
    try {
      const effectiveHosts = hosts.map((host) => resolveEffectiveHost(host));
      const result = await startAllTunnels(
        scope,
        (rule) => {
          const rawHost = rule.hostId ? hostById.get(rule.hostId) : undefined;
          return rawHost ? resolveEffectiveHost(rawHost) : undefined;
        },
        effectiveHosts,
        keys,
        identities,
        terminalSettings,
        knownHosts,
        t("pf.error.hostNotFound"),
      );
      if (result.failed > 0 && result.started > 0) {
        toast.warning(
          t("pf.toast.startAll.partial", { started: result.started, failed: result.failed }),
          title,
        );
      } else if (result.failed > 0) {
        toast.error(
          t("pf.toast.startAll.failed", { count: result.failed }),
          title,
        );
      } else if (result.started > 0) {
        toast.success(
          t("pf.toast.startAll.success", { count: result.started }),
          title,
        );
      }
    } finally {
      setPendingOperations((prev) => {
        const next = new Set(prev);
        for (const rule of startableRules) next.delete(rule.id);
        return next;
      });
      setBulkAction(null);
    }
  };

  const handleStopAll = async (scope: PortForwardingRule[], title: string, global = false) => {
    const stoppableRules = scope.filter(canStop);
    if (bulkAction || (!stoppableRules.length && !(global && hasAnyRuntimeTunnel()))) return;
    setBulkAction("stop");
    setPendingOperations((prev) => {
      const next = new Set(prev);
      for (const rule of stoppableRules) next.add(rule.id);
      return next;
    });
    try {
      const result = global ? await stopAllTunnels(scope) : await stopSelectedTunnels(scope);
      if (result.failed > 0 && result.stopped > 0) {
        toast.warning(
          t("pf.toast.stopAll.partial", { stopped: result.stopped, failed: result.failed }),
          title,
        );
      } else if (result.failed > 0) {
        toast.error(
          t("pf.toast.stopAll.failed", { count: result.failed }),
          title,
        );
      } else if (result.stopped > 0) {
        toast.success(
          t("pf.toast.stopAll.success", { count: result.stopped }),
          title,
        );
      }
    } finally {
      setPendingOperations((prev) => {
        const next = new Set(prev);
        for (const rule of stoppableRules) next.delete(rule.id);
        return next;
      });
      setBulkAction(null);
    }
  };

  // Wizard state
  const [showWizard, setShowWizard] = useState(false);
  const [wizardStep, setWizardStep] = useState<WizardStep>("type");
  const [wizardType, setWizardType] = useState<PortForwardingType>("local");
  const [draftRule, setDraftRule] = useState<Partial<PortForwardingRule>>({
    label: "",
    type: "local",
    localPort: undefined,
    bindAddress: "127.0.0.1",
    remoteHost: "",
    remotePort: undefined,
    hostId: undefined,
  });
  const [isEditing, setIsEditing] = useState(false);
  const [showHostSelector, setShowHostSelector] = useState(false);

  // Edit panel state (separate from wizard)
  const [showEditPanel, setShowEditPanel] = useState(false);
  const [editingRule, setEditingRule] = useState<PortForwardingRule | null>(
    null,
  );
  const [editDraft, setEditDraft] = useState<Partial<PortForwardingRule>>({});

  // New forwarding form mode (skip wizard, all-in-one form)
  const [showNewForm, setShowNewForm] = useState(false);
  const [newFormDraft, setNewFormDraft] = useState<Partial<PortForwardingRule>>(
    {
      label: "",
      type: "local",
      localPort: undefined,
      bindAddress: "127.0.0.1",
      remoteHost: "",
      remotePort: undefined,
      hostId: undefined,
    },
  );

  // New forwarding menu
  const [showNewMenu, setShowNewMenu] = useState(false);

  // Delete confirmation dialog state for active tunnels
  const [showDeleteConfirm, setShowDeleteConfirm] = useState(false);
  const [ruleToDelete, setRuleToDelete] = useState<PortForwardingRule | null>(null);
  const [isDeleting, setIsDeleting] = useState(false);

  // Reset wizard
  const resetWizard = () => {
    setWizardStep("type");
    setWizardType("local");
    setDraftRule({
      label: "",
      type: "local",
      localPort: undefined,
      bindAddress: "127.0.0.1",
      remoteHost: "",
      remotePort: undefined,
      hostId: undefined,
    });
    setIsEditing(false);
  };

  // Reset new form
  const resetNewForm = () => {
    setNewFormDraft({
      label: "",
      type: "local",
      localPort: undefined,
      bindAddress: "127.0.0.1",
      remoteHost: "",
      remotePort: undefined,
      hostId: undefined,
    });
  };

  // Start new rule - wizard or form based on user preference
  const startNewRule = (type: PortForwardingType) => {
    setShowNewMenu(false);
    // The new-rule flow replaces an open editor; never leave both side panels mounted.
    setShowEditPanel(false);
    setEditingRule(null);
    setEditDraft({});
    setSelectedRuleId(null);
    setShowHostSelector(false);

    if (preferFormMode) {
      // Form mode: show all-in-one form
      resetNewForm();
      setNewFormDraft((prev) => ({ ...prev, type, groupId: filters.groupId || undefined }));
      setShowNewForm(true);
      setShowWizard(false);
    } else {
      // Wizard mode
      resetWizard();
      setWizardType(type);
      setDraftRule((prev) => ({ ...prev, type, groupId: filters.groupId || undefined }));
      setShowWizard(true);
      setShowNewForm(false);
      setWizardStep("type");
    }
  };

  // Skip wizard and switch to form mode
  const skipWizardToForm = () => {
    // Save preference
    setPreferFormMode(true);

    // Transfer current draft to form
    setNewFormDraft({
      ...draftRule,
      type: wizardType,
    });
    setShowWizard(false);
    setShowNewForm(true);
  };

  // Open wizard from form
  const openWizardFromForm = () => {
    // User opens wizard - prefer wizard mode next time
    setPreferFormMode(false);

    // Transfer current form draft to wizard
    setWizardType(newFormDraft.type || "local");
    setDraftRule({ ...newFormDraft });
    setShowNewForm(false);
    setShowWizard(true);
    setWizardStep("type");
  };

  // Save new rule from form
  const saveNewFormRule = () => {
    const label =
      newFormDraft.label?.trim() ||
      (() => {
        switch (newFormDraft.type) {
          case "local":
            return `Local:${newFormDraft.localPort} → ${newFormDraft.remoteHost}:${newFormDraft.remotePort}`;
          case "remote":
            return `Remote:${newFormDraft.localPort} → ${newFormDraft.remoteHost}:${newFormDraft.remotePort}`;
          case "dynamic":
            return `SOCKS:${newFormDraft.localPort}`;
          default:
            return "New Rule";
        }
      })();

    addRule({
      label,
      type: newFormDraft.type || "local",
      groupId: newFormDraft.groupId,
      tags: newFormDraft.tags,
      localPort: newFormDraft.localPort!,
      bindAddress: newFormDraft.bindAddress || "127.0.0.1",
      remoteHost: newFormDraft.remoteHost,
      remotePort: newFormDraft.remotePort,
      hostId: newFormDraft.hostId,
      autoStart: newFormDraft.autoStart ?? false,
      autoReconnect: isPortForwardingAutoReconnectEnabled(newFormDraft),
    });

    setShowNewForm(false);
    resetNewForm();
  };

  // Close new form
  const closeNewForm = () => {
    setShowNewForm(false);
    resetNewForm();
  };

  // Check if new form is valid
  const isNewFormValid = (): boolean => {
    if (
      !newFormDraft.localPort ||
      newFormDraft.localPort <= 0 ||
      newFormDraft.localPort >= 65536
    )
      return false;
    if (!newFormDraft.hostId) return false;
    if (newFormDraft.type !== "dynamic") {
      if (!newFormDraft.remoteHost || !newFormDraft.remotePort) return false;
    }
    return true;
  };

  // Edit existing rule - open edit panel
  const startEditRule = (rule: PortForwardingRule) => {
    setShowNewMenu(false);
    setSelectedRuleId(rule.id);
    setEditingRule(rule);
    setEditDraft({ ...rule });
    setShowEditPanel(true);
    setShowWizard(false);
    setShowNewForm(false);
  };

  // Save edited rule
  const saveEditedRule = () => {
    if (editingRule && editDraft.id) {
      updateRule(editDraft.id, changedForwardFields(editingRule, editDraft));
      setShowEditPanel(false);
      setEditingRule(null);
      setEditDraft({});
    }
  };

  // Close edit panel
  const closeEditPanel = useCallback(() => {
    setShowEditPanel(false);
    setEditingRule(null);
    setEditDraft({});
    setSelectedRuleId(null);
  }, [setSelectedRuleId]);

  // Handle delete with confirmation
  const handleDeleteRule = useCallback(
    (rule: PortForwardingRule) => {
      setRuleToDelete(rule);
      setShowDeleteConfirm(true);
    },
    [],
  );

  // Confirm delete; active tunnels are stopped first.
  const confirmDeleteRule = useCallback(async () => {
    if (!ruleToDelete) return;

    setIsDeleting(true);
    try {
      const stopped = await stopRuntimeTunnelBeforeDelete(
        ruleToDelete.id,
        stopTunnel,
      );
      if (!stopped) return;
      if (editingRule?.id === ruleToDelete.id) {
        closeEditPanel();
      }
      deleteRule(ruleToDelete.id);
    } finally {
      setIsDeleting(false);
      setShowDeleteConfirm(false);
      setRuleToDelete(null);
    }
  }, [ruleToDelete, stopTunnel, deleteRule, editingRule, closeEditPanel]);

  const deleteTargetIsActive = Boolean(
    ruleToDelete && hasRuntimeTunnel(ruleToDelete.id),
  );

  // Handle wizard navigation
  // Flow for local: type -> local-config -> destination -> host-selection
  // Flow for remote: type -> remote-host-selection (select host first) -> remote-config (port on remote) -> destination -> label
  // Flow for dynamic: type -> local-config -> host-selection
  const getNextStep = (): WizardStep | null => {
    switch (wizardStep) {
      case "type":
        if (wizardType === "dynamic") return "local-config";
        if (wizardType === "local") return "local-config";
        if (wizardType === "remote") return "remote-host-selection";
        return null;
      case "local-config":
        if (wizardType === "dynamic") return "host-selection";
        if (wizardType === "local") return "destination";
        return null;
      case "remote-host-selection":
        return "remote-config";
      case "remote-config":
        return "destination";
      case "destination":
        if (wizardType === "remote") return "label";
        return "host-selection"; // Host selection is last for local
      case "host-selection":
        return null;
      case "label":
        return null;
      default:
        return null;
    }
  };

  const getPrevStep = (): WizardStep | null => {
    switch (wizardStep) {
      case "type":
        return null;
      case "local-config":
        return "type";
      case "remote-host-selection":
        return "type";
      case "remote-config":
        return "remote-host-selection";
      case "destination":
        if (wizardType === "local") return "local-config";
        if (wizardType === "remote") return "remote-config";
        return null;
      case "host-selection":
        if (wizardType === "dynamic") return "local-config";
        return "destination";
      case "label":
        return "destination";
      default:
        return null;
    }
  };

  const canProceed = (): boolean => {
    switch (wizardStep) {
      case "type":
        // Type step just shows description, always can proceed
        return true;
      case "local-config":
        return !!(
          draftRule.localPort &&
          draftRule.localPort > 0 &&
          draftRule.localPort < 65536
        );
      case "remote-host-selection":
        return !!draftRule.hostId;
      case "remote-config":
        return !!(
          draftRule.localPort &&
          draftRule.localPort > 0 &&
          draftRule.localPort < 65536
        );
      case "destination":
        return !!(
          draftRule.remoteHost &&
          draftRule.remotePort &&
          draftRule.remotePort > 0
        );
      case "host-selection":
        return !!draftRule.hostId;
      case "label":
        return true; // Label is optional
      default:
        return false;
    }
  };

  const isLastStep = (): boolean => {
    return getNextStep() === null;
  };

  // Save rule
  const saveRule = () => {
    // Generate label if not provided
    const label = draftRule.label?.trim() || generateRuleLabel();

    if (isEditing && draftRule.id) {
      updateRule(draftRule.id, { ...draftRule, label });
    } else {
      addRule({
        label,
        type: wizardType,
        groupId: draftRule.groupId,
        tags: draftRule.tags,
        localPort: draftRule.localPort!,
        bindAddress: draftRule.bindAddress || "127.0.0.1",
        remoteHost: draftRule.remoteHost,
        remotePort: draftRule.remotePort,
        hostId: draftRule.hostId,
        autoStart: draftRule.autoStart ?? false,
        autoReconnect: isPortForwardingAutoReconnectEnabled(draftRule),
      });
    }

    setShowWizard(false);
    resetWizard();
  };

  const generateRuleLabel = (): string => {
    return buildRuleLabel(
      wizardType,
      draftRule.localPort,
      draftRule.remoteHost,
      draftRule.remotePort,
    );
  };

  // Render wizard panel content
  const hasRules = matches.length > 0 || (library.showGroups && !filtered);
  const busy = bulkAction !== null || pendingOperations.size > 0;
  const controls = { library, busy, open: setAction };
  const panelOpen = showEditPanel || showWizard || showNewForm || showHostSelector;
  // The inline editor is resizable, so use the list width, not the window width.
  const bulkButtonClass = cn(
    vaultHeaderSecondaryButtonClass,
    "w-7 px-0 @[480px]:w-10",
    panelOpen ? "@[640px]:w-auto @[640px]:px-3" : "@[800px]:w-auto @[800px]:px-3",
  );
  const bulkLabelClass = cn(
    "hidden max-w-28 truncate",
    panelOpen ? "@[640px]:inline" : "@[800px]:inline",
  );
  const organization = (draft: Partial<PortForwardingRule>, setDraft: typeof setEditDraft) => (
    <OrganizationFields library={library} draft={draft} onChange={patch => setDraft(prev => ({ ...prev, ...patch }))}/>
  );

  return (
    <div className="flex h-full relative">
      {/* Main Content */}
      <div className="@container flex min-h-0 min-w-0 flex-1 flex-col">
        <VaultPageHeader
          className="z-20"
          dataSection="vault-forwarding-header"
          contentClassName="flex-nowrap gap-x-1 px-2 @[480px]:gap-x-2 @[480px]:px-4 @[640px]:gap-x-3"
        >
          <VaultHeaderSearch
            placeholder={t("pf.manage.search")}
            aria-label={t("pf.manage.search")}
            className="min-w-0 flex-1 @max-[320px]:[&>svg]:hidden"
            inputClassName="text-ellipsis @max-[320px]:px-1"
            value={filters.search ?? ""}
            onChange={(e) => library.updateFilters({ ...filters, search: e.target.value })}
          />

          <div className="flex shrink-0 items-center gap-1 @[480px]:gap-2">
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant="secondary"
                  className={bulkButtonClass}
                  onClick={() => { void handleStartAll(targets, startTitle); }}
                  disabled={busy || !targets.some(canStart)}
                  aria-label={startTitle}
                >
                  {bulkAction === "start" ? (
                    <Loader2 size={14} className="animate-spin" />
                  ) : (
                    <Play size={14} />
                  )}
                  <span className={bulkLabelClass}>{startTitle}</span>
                </Button>
              </TooltipTrigger>
              <TooltipContent>{startTitle}</TooltipContent>
            </Tooltip>

            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant="secondary"
                  className={bulkButtonClass}
                  onClick={() => { void handleStopAll(targets, stopTitle, globalScope); }}
                  disabled={busy || (!targets.some(canStop) && !(globalScope && hasAnyRuntimeTunnel()))}
                  aria-label={stopTitle}
                >
                  {bulkAction === "stop" ? (
                    <Loader2 size={14} className="animate-spin" />
                  ) : (
                    <Square size={14} />
                  )}
                  <span className={bulkLabelClass}>{stopTitle}</span>
                </Button>
              </TooltipTrigger>
              <TooltipContent>{stopTitle}</TooltipContent>
            </Tooltip>
          </div>

          <div className="flex shrink-0 items-center @[480px]:gap-1 @max-[480px]:[&_.lucide-chevron-down]:hidden @max-[480px]:[&_.lucide-chevron-up]:hidden">
            {/* View mode toggle */}
            <Dropdown>
              <DropdownTrigger asChild>
                <Button variant="ghost" size="icon" aria-label={t(viewMode === "grid" ? "pf.view.grid" : "pf.view.list")} className="h-10 w-7 @[480px]:w-10">
                  {viewMode === "grid" ? (
                    <LayoutGrid size={16} />
                  ) : (
                    <ListIcon size={16} />
                  )}
                  <ChevronDown size={10} className="ml-0.5" />
                </Button>
              </DropdownTrigger>
              <DropdownContent className="w-44" align="end">
                <Button variant="ghost" className="h-9 w-full justify-start border-b border-border/40"
                  onClick={() => library.setGrouped(!library.grouped)}>
                  {t("pf.manage.grouped")}{library.grouped && <Check size={12} className="ml-auto"/>}
                </Button>
                <Button
                  variant={viewMode === "grid" ? "secondary" : "ghost"}
                  className="w-full justify-start gap-2 h-9"
                  onClick={() => setViewMode("grid")}
                >
                  <LayoutGrid size={14} /> {t("pf.view.grid")}
                  {viewMode === "grid" && (
                    <Check size={12} className="ml-auto" />
                  )}
                </Button>
                <Button
                  variant={viewMode === "list" ? "secondary" : "ghost"}
                  className="w-full justify-start gap-2 h-9"
                  onClick={() => setViewMode("list")}
                >
                  <ListIcon size={14} /> {t("pf.view.list")}
                  {viewMode === "list" && (
                    <Check size={12} className="ml-auto" />
                  )}
                </Button>
              </DropdownContent>
            </Dropdown>

            <ForwardMenus library={library}/>
          </div>

          {!panelOpen && (
            <Dropdown open={showNewMenu} onOpenChange={setShowNewMenu}>
              <DropdownTrigger asChild>
                <Button
                  aria-label={t("pf.action.newForwarding")}
                  title={t("pf.action.newForwarding")}
                  className="h-10 w-7 shrink-0 gap-1 px-0 @[480px]:w-auto @[480px]:px-2 @[640px]:gap-2 @[640px]:px-3"
                >
                  <Zap size={14} />
                  <span className="hidden max-w-32 truncate @[640px]:inline">{t("pf.action.newForwarding")}</span>
                  <ChevronDown
                    size={14}
                    className={cn(
                      "hidden transition-transform @[480px]:inline",
                      showNewMenu ? "rotate-180" : "",
                    )}
                  />
                </Button>
              </DropdownTrigger>
              <DropdownContent className="w-max flex flex-col" align="end" sideOffset={8}>
                <Button
                  variant="ghost"
                  className="justify-start gap-3 h-10 px-3 whitespace-nowrap"
                  onClick={() => startNewRule("local")}
                >
                  <Globe size={16} className="text-blue-500" />
                  {getTypeMenuLabel(t, "local")}
                </Button>
                <Button
                  variant="ghost"
                  className="justify-start gap-3 h-10 px-3 whitespace-nowrap"
                  onClick={() => startNewRule("remote")}
                >
                  <Server size={16} className="text-orange-500" />
                  {getTypeMenuLabel(t, "remote")}
                </Button>
                <Button
                  variant="ghost"
                  className="justify-start gap-3 h-10 px-3 whitespace-nowrap"
                  onClick={() => startNewRule("dynamic")}
                >
                  <Shuffle size={16} className="text-purple-500" />
                  {getTypeMenuLabel(t, "dynamic")}
                </Button>
              </DropdownContent>
            </Dropdown>
          )}
        </VaultPageHeader>

        <ForwardToolbar {...controls}/>
        {/* Rules List */}
        <div className="flex-1 overflow-y-auto">
          {!hasRules ? (
            <div className="flex h-full flex-col items-center justify-center p-3 text-muted-foreground">
              <div className="h-16 w-16 rounded-2xl bg-secondary/80 flex items-center justify-center mb-4">
                <Zap size={32} className="opacity-60" />
              </div>
              <h3 className="text-lg font-semibold text-foreground mb-2">
                {t(filtered ? "pf.manage.empty" : "pf.empty.title")}
              </h3>
              <p className="text-sm text-center max-w-sm">
                {filtered ? "" : t("pf.empty.desc")}
              </p>
            </div>
          ) : (
            <div className="space-y-3 p-3" ref={ruleListRef}
              onDragOverCapture={ruleReorder.handleDragOverCapture}
              onDragOver={ruleReorder.handleDragOver}
              onDropCapture={ruleReorder.handleDropCapture}
              onDragEndCapture={ruleReorder.handleDragEndCapture}>
              {library.sections.map(({group, rules: members}) => (
                <section key={group?.id ?? ""} className="space-y-2">
                  {library.showGroups && <ForwardGroupHeader {...controls} group={group} rules={members}
                    canStart={members.some(canStart)} canStop={members.some(canStop)}
                    start={() => void handleStartAll(members, group?.name ?? t("pf.manage.ungrouped"))}
                    stop={() => void handleStopAll(members, group?.name ?? t("pf.manage.ungrouped"))}/>}
                  {members.length > 0 && (!library.showGroups || !library.collapsed.has(group?.id ?? "")) && (
                    <div className={viewMode === "grid"
                      ? "grid gap-3 grid-cols-[repeat(auto-fill,minmax(min(100%,300px),1fr))]"
                      : "flex flex-col gap-1"}>
                      {members.map((rule) => (
                        <RuleCard
                          key={rule.id}
                          rule={rule}
                          host={hostById.get(rule.hostId)}
                          viewMode={viewMode}
                          checked={library.selection.has(rule.id)}
                          onCheck={() => library.toggleSelection(rule.id)}
                          groupName={!library.showGroups ? library.groupById.get(rule.groupId)?.name : undefined}
                          isSelected={selectedRuleId === rule.id && showEditPanel}
                          isPending={pendingOperations.has(rule.id)}
                          canStop={hasRuntimeTunnel(rule.id)}
                          reorderProps={ruleReorder.getItemReorderProps(rule.id, `rule:${rule.id}`)}
                          onSelect={() => {
                            if (selected.length) return library.toggleSelection(rule.id);
                            startEditRule(rule);
                          }}
                          onEdit={() => startEditRule(rule)}
                          onDuplicate={() => duplicateRule(rule.id)}
                          onDelete={() => handleDeleteRule(rule)}
                          onStart={() => handleStartTunnel(rule)}
                          onStop={() => handleStopTunnel(rule)}
                        />
                      ))}
                    </div>)}
                </section>
              ))}
            </div>
          )}
        </div>
      </div>

      {/* Edit Panel - shown when a rule is selected */}
      {showEditPanel && editingRule && !showHostSelector && (
        <EditPanel
          key={editingRule.id}
          rule={editingRule}
          organization={organization(editDraft, setEditDraft)}
          draft={editDraft}
          hosts={hosts}
          onDraftChange={(updates) =>
            setEditDraft((prev) => ({ ...prev, ...updates }))
          }
          onSave={saveEditedRule}
          onClose={closeEditPanel}
          onDuplicate={() => {
            duplicateRule(editingRule.id);
            closeEditPanel();
          }}
          onDelete={() => handleDeleteRule(editingRule)}
          onOpenHostSelector={() => setShowHostSelector(true)}
          {...portForwardingPanelResizeProps}
        />
      )}

      {/* Wizard Panel */}
      {showWizard && !showHostSelector && (
        <AsidePanel
          open={true}
          onClose={() => {
            setShowWizard(false);
            resetWizard();
          }}
          title={isEditing ? t("pf.wizard.editTitle") : t("pf.wizard.newTitle")}
          width="w-[360px]"
          layout="inline"
          {...portForwardingPanelResizeProps}
          showBackButton={!!getPrevStep()}
          onBack={
            getPrevStep()
              ? () => {
                const prev = getPrevStep();
                if (prev) setWizardStep(prev);
              }
              : undefined
          }
        >
          <AsidePanelContent>
            <WizardContent
              step={wizardStep}
              type={wizardType}
              draft={draftRule}
              hosts={hosts}
              onTypeChange={(type) => {
                setWizardType(type);
                setDraftRule((prev) => ({ ...prev, type }));
              }}
              onDraftChange={(updates) =>
                setDraftRule((prev) => ({ ...prev, ...updates }))
              }
              onOpenHostSelector={() => setShowHostSelector(true)}
            />
            {isLastStep() && organization(draftRule, setDraftRule)}
          </AsidePanelContent>
          <AsidePanelFooter className="space-y-2">
            <Button
              className="w-full h-10"
              disabled={!canProceed()}
              onClick={() => {
                if (isLastStep()) {
                  saveRule();
                } else {
                  const next = getNextStep();
                  if (next) setWizardStep(next);
                }
              }}
            >
              {isLastStep()
                ? isEditing
                  ? t("pf.wizard.saveChanges")
                  : t("pf.wizard.done")
                : t("pf.wizard.continue")}
            </Button>
            <Button
              variant="ghost"
              className="w-full h-10 text-muted-foreground hover:text-foreground hover:bg-foreground/5"
              onClick={() => {
                if (isEditing) {
                  setShowWizard(false);
                  resetWizard();
                } else {
                  skipWizardToForm();
                }
              }}
            >
              {isEditing ? t("pf.wizard.cancel") : t("pf.wizard.skipWizard")}
            </Button>
          </AsidePanelFooter>
        </AsidePanel>
      )}

      {/* Host Selector Overlay */}
      {showHostSelector && (
        <SelectHostPanel
          hosts={hosts}
          customGroups={_customGroups}
          selectedHostIds={
            showEditPanel
              ? editDraft.hostId
                ? [editDraft.hostId]
                : []
              : showNewForm
                ? newFormDraft.hostId
                  ? [newFormDraft.hostId]
                  : []
                : draftRule.hostId
                  ? [draftRule.hostId]
                  : []
          }
          multiSelect={false}
          onSelect={(host) => {
            if (showEditPanel) {
              setEditDraft((prev) => ({ ...prev, hostId: host.id }));
            } else if (showNewForm) {
              setNewFormDraft((prev) => ({ ...prev, hostId: host.id }));
            } else {
              setDraftRule((prev) => ({ ...prev, hostId: host.id }));
            }
            setShowHostSelector(false);
          }}
          onBack={() => setShowHostSelector(false)}
          onContinue={() => setShowHostSelector(false)}
          availableKeys={keys}
          identities={identities}
          proxyProfiles={proxyProfiles}
          managedSources={managedSources}
          onSaveHost={onSaveHost}
          onCreateGroup={_onCreateGroup}
          width="w-[360px]"
          layout="inline"
          {...portForwardingPanelResizeProps}
        />
      )}

      {/* New Form Panel (skip wizard mode) */}
      {showNewForm && !showHostSelector && (
        <NewFormPanel
          organization={organization(newFormDraft, setNewFormDraft)}
          draft={newFormDraft}
          hosts={hosts}
          onDraftChange={(updates) =>
            setNewFormDraft((prev) => ({ ...prev, ...updates }))
          }
          onSave={saveNewFormRule}
          onClose={closeNewForm}
          onOpenHostSelector={() => setShowHostSelector(true)}
          onOpenWizard={openWizardFromForm}
          isValid={isNewFormValid()}
          {...portForwardingPanelResizeProps}
        />
      )}

      {action && <OrganizationDialog library={library} action={action} close={() => setAction(null)}
        onDelete={async ids => {
          setBulkAction("delete");
          try {
            const failed = await deleteRules(ids);
            if (editingRule && ids.includes(editingRule.id) && !failed.includes(editingRule.id)) closeEditPanel();
            library.setSelection(new Set(failed));
            if (failed.length) toast.error(t("pf.manage.deleteFailed", {count: failed.length}));
          } finally { setBulkAction(null); }
        }}/>}
      <VaultDeleteConfirmDialog
        open={showDeleteConfirm}
        title={t("vault.deleteConfirm.title", {
          name: ruleToDelete?.label ?? "",
        })}
        description={
          deleteTargetIsActive
            ? t("pf.deleteActive.desc", { label: ruleToDelete?.label ?? "" })
            : t("vault.deleteConfirm.portForwardingDesc")
        }
        confirmLabel={deleteTargetIsActive ? t("pf.deleteActive.confirm") : undefined}
        disabled={isDeleting}
        onOpenChange={(open) => {
          setShowDeleteConfirm(open);
          if (!open) setRuleToDelete(null);
        }}
        onConfirm={() => {
          void confirmDeleteRule();
        }}
      />
    </div>
  );
};

export default PortForwarding;
