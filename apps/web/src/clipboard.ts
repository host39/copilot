/**
 * Copies text to the clipboard. `navigator.clipboard` exists only on secure origins (HTTPS or
 * localhost), and a self-hosted copy is often served over plain HTTP, so without it the text is
 * selected in a hidden field and copied with the older `execCommand`. Resolves whether it worked.
 */
export async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Refused (no permission or focus): try the fallback.
  }
  const field = document.createElement("textarea");
  field.value = text;
  field.setAttribute("readonly", "");
  field.style.position = "fixed";
  field.style.opacity = "0";
  document.body.append(field);
  field.select();
  try {
    return document.execCommand("copy");
  } catch {
    return false;
  } finally {
    field.remove();
  }
}
