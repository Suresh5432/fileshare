// What the operator publishes. The server puts it in the HTML in place of `{{…}}`: in
// the text, and in <meta> tags, so React finds the same words when it takes over.
const fromPage = (name, placeholder) => (typeof document === "undefined"
  ? placeholder
  : document.querySelector(`meta[name="${name}"]`)?.content ?? "");

export const supportEmail = () => fromPage("support-email", "{{SUPPORT_EMAIL}}");
export const backupDays = () => fromPage("backup-days", "{{BACKUP_DAYS}}");
