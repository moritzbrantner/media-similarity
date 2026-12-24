import type { IdentityKind, InversePersonEntry, InverseSpeakerEntry } from "../../types";

export type RegistryEntry = InversePersonEntry | InverseSpeakerEntry;

export type RegistryIdentity = {
  id: string;
  kind: IdentityKind;
};

export function registryName(entry: { id: string; label: string | null }) {
  return entry.label?.trim() || entry.id;
}
