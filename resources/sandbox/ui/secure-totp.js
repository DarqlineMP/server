// Adds an authenticator app to the account the player signed in to. The key and the recovery codes come over the secure
// control channel and are shown once.
const statusLine = document.getElementById("status");

async function enroll() {
  try {
    const reply = await darqlinemp.secure("totp_enroll", []);
    if (!reply.ok) {
      statusLine.textContent = reply.fields[1] || "The server gave no key.";
      return;
    }
    document.getElementById("secret").value = reply.fields[0];
    statusLine.textContent = "";
  } catch (e) {
    statusLine.textContent = `The secure channel failed (${e.message}).`;
  }
}

document.getElementById("confirm").addEventListener("submit", async (event) => {
  event.preventDefault();
  try {
    const reply = await darqlinemp.secure("totp_confirm", [document.getElementById("code").value]);
    statusLine.textContent = reply.ok
      ? `Turned on. Recovery codes, each good once: ${reply.fields.join(" ")}`
      : reply.fields[1] || "The server refused.";
  } catch (e) {
    statusLine.textContent = `The secure channel failed (${e.message}).`;
  }
});

document.getElementById("close").addEventListener("click", () => darqlinemp.action("close"));

enroll();
