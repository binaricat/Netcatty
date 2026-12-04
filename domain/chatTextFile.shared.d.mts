export type ChatTextFile = { name: string; content: string };
export function chatTextFileExtension(name: string): string;
export function validateChatTextFile(value: unknown): ChatTextFile | null;
