export function isMacOS(): boolean {
  if (typeof navigator === "undefined") return true;
  const ua = `${navigator.platform ?? ""} ${navigator.userAgent ?? ""}`;
  return /Mac|iPhone|iPad|iPod/i.test(ua);
}
