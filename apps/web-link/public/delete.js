// The account deletion request form at /account/delete.
const form = document.getElementById("request");
const status = document.getElementById("status");
const send = document.getElementById("send");

form.addEventListener("submit", async (event) => {
  event.preventDefault();
  status.classList.remove("error");
  status.textContent = "Sending…";
  send.disabled = true;
  const field = (name) => form.elements.namedItem(name).value;
  try {
    const response = await fetch("/v1/deletion-requests", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        contact: field("contact"),
        account_hint: field("account_hint"),
        details: field("details"),
      }),
    });
    const body = await response.json().catch(() => ({}));
    if (response.status === 201 && typeof body.reference === "string") {
      form.hidden = true;
      status.textContent =
        `Request received. Your reference is ${body.reference}. ` +
        "Support will write to the address you gave.";
      return;
    }
    if (response.status === 429) {
      throw new Error("Too many requests from here. Try again later.");
    }
    throw new Error(body.error || `The request failed (${response.status}).`);
  } catch (error) {
    status.classList.add("error");
    status.textContent =
      error instanceof TypeError ? "Could not reach the server. Try again." : error.message;
  } finally {
    send.disabled = false;
  }
});
