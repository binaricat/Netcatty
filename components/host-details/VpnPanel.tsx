import { Shield, ShieldCheck, ShieldOff } from "lucide-react";
import React, { useMemo } from "react";
import { useI18n } from "../../application/i18n/I18nProvider";
import { useVpnTunnels } from "../../application/state/useVpnTunnels";
import { formatVpnProfileEndpoint } from "../../domain/vpn";
import type { VpnProfile } from "../../types";
import { Badge } from "../ui/badge";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "../ui/select";

export interface VpnSelectorProps {
  vpnProfiles: readonly VpnProfile[];
  selectedVpnProfileId?: string;
  directVpn?: boolean;
  /** Inherited VPN profile from an ancestor group (when host/child leaves VPN unset). */
  inheritedVpnProfile?: VpnProfile;
  inheritedFromGroup?: string;
  /** Whether this selector supports "Inherit from group" vs direct root choice. */
  allowInherit?: boolean;
  onChange: (next: { vpnProfileId?: string; directVpn?: boolean }) => void;
}

const VALUE_INHERIT = "__inherit__";
const VALUE_DIRECT = "__direct__";

export const VpnSelector: React.FC<VpnSelectorProps> = ({
  vpnProfiles,
  selectedVpnProfileId,
  directVpn = false,
  inheritedVpnProfile,
  inheritedFromGroup,
  allowInherit = true,
  onChange,
}) => {
  const { t } = useI18n();
  const { statusesByProfileId } = useVpnTunnels();

  const selectedProfile = useMemo(
    () => vpnProfiles.find((p) => p.id === selectedVpnProfileId),
    [vpnProfiles, selectedVpnProfileId],
  );
  const hasMissingProfile = Boolean(selectedVpnProfileId && !selectedProfile && !directVpn);

  const effectiveProfile = directVpn
    ? undefined
    : selectedProfile || (allowInherit ? inheritedVpnProfile : undefined);
  const effectiveStatus = effectiveProfile
    ? statusesByProfileId[effectiveProfile.id]
    : undefined;

  const currentValue = directVpn
    ? VALUE_DIRECT
    : selectedVpnProfileId
      ? selectedVpnProfileId
      : allowInherit
        ? VALUE_INHERIT
        : VALUE_DIRECT;

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-1.5 text-xs font-medium text-foreground">
          {effectiveStatus?.state === "connected" ? (
            <ShieldCheck size={14} className="text-emerald-500" />
          ) : directVpn ? (
            <ShieldOff size={14} className="text-muted-foreground" />
          ) : (
            <Shield size={14} className="text-muted-foreground" />
          )}
          <span>{t("hostDetails.vpn.label")}</span>
        </div>
        {effectiveStatus?.state === "connected" && (
          <Badge
            variant="outline"
            className="text-[10px] h-5 border-emerald-500/40 bg-emerald-500/10 text-emerald-600 dark:text-emerald-400"
          >
            {t("vpn.status.connected")}
            {effectiveStatus.assignedIp ? ` · ${effectiveStatus.assignedIp}` : ""}
          </Badge>
        )}
      </div>

      <Select
        value={currentValue}
        onValueChange={(value) => {
          if (value === VALUE_INHERIT) {
            onChange({ vpnProfileId: undefined, directVpn: undefined });
          } else if (value === VALUE_DIRECT) {
            onChange({
              vpnProfileId: undefined,
              directVpn: allowInherit ? true : undefined,
            });
          } else {
            onChange({ vpnProfileId: value, directVpn: undefined });
          }
        }}
      >
        <SelectTrigger className="h-9 text-xs" aria-label={t("hostDetails.vpn.label")}>
          <SelectValue placeholder={t("hostDetails.vpn.none")} />
        </SelectTrigger>
        <SelectContent>
          {allowInherit && (
            <SelectItem value={VALUE_INHERIT}>
              {inheritedVpnProfile
                ? t("hostDetails.vpn.inheritProfile", {
                    name: inheritedVpnProfile.label,
                    group: inheritedFromGroup || "",
                  })
                : t("hostDetails.vpn.inheritNone")}
            </SelectItem>
          )}
          <SelectItem value={VALUE_DIRECT}>{t("hostDetails.vpn.direct")}</SelectItem>
          {vpnProfiles.map((profile) => (
            <SelectItem key={profile.id} value={profile.id}>
              {profile.label} ({formatVpnProfileEndpoint(profile)})
            </SelectItem>
          ))}
        </SelectContent>
      </Select>

      {hasMissingProfile && (
        <div className="rounded-md border border-destructive/30 bg-destructive/10 p-2 text-xs text-destructive">
          {t("hostDetails.vpn.missingProfile")}
        </div>
      )}
    </div>
  );
};
