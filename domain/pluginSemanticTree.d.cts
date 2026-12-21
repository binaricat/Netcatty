import type { HostUiOpV2, SemanticNode } from "@netcatty/plugin-contract";

export function createSemanticTree(): (ops: HostUiOpV2[]) => SemanticNode[];
export function createSemanticTree(validate: (node: SemanticNode) => boolean): (ops: HostUiOpV2[]) => void;
