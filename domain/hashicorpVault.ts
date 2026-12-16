/**
 * Global HashiCorp Vault defaults, applied to hosts that leave a field empty.
 * Per-host values always take precedence.
 */

export interface HashicorpVaultGlobalSettings {
  address: string;
  oidcPath: string;
}

export interface HashicorpVaultHostConfig {
  enabled?: boolean;
  address?: string;
  oidcPath?: string;
  secretPrefix?: string;
  secretPath?: string;
}

export const DEFAULT_HASHICORP_VAULT_OIDC_PATH = "RHSSO";

export const HASHICORP_VAULT_OIDC_PATH_PRESETS: readonly string[] = [DEFAULT_HASHICORP_VAULT_OIDC_PATH];

export const resolveHashicorpVaultConfig = (
  hostConfig: HashicorpVaultHostConfig,
  globals: HashicorpVaultGlobalSettings,
): HashicorpVaultHostConfig => ({
  ...hostConfig,
  address: hostConfig.address?.trim() || globals.address.trim() || undefined,
  oidcPath: hostConfig.oidcPath?.trim() || globals.oidcPath.trim() || undefined,
});
