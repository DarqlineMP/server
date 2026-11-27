// The sign-in form of a connection waiting in PreAuth. What the player types goes to the server's auth resource through
// `darqlinemp.secure`, over the secure control channel; nothing of it travels in a game packet.
const forms = {
  login: document.getElementById("login"),
  totp: document.getElementById("totp"),
  recover: document.getElementById("recover"),
};
const statusLine = document.getElementById("status");
const value = (id) => document.getElementById(id).value;

function show(name) {
  for (const [key, form] of Object.entries(forms)) form.hidden = key !== name;
}

// Sends one request and returns the first reply field when the resource took it; shows the reason otherwise.
async function ask(action, fields, waiting) {
  statusLine.textContent = waiting;
  try {
    const reply = await darqlinemp.secure(action, fields);
    if (reply.ok) return reply.fields[0];
    statusLine.textContent = reply.fields[1] || "The server refused.";
  } catch (e) {
    statusLine.textContent = `The secure channel failed (${e.message}).`;
  }
  return null;
}

forms.login.addEventListener("submit", async (event) => {
  event.preventDefault();
  const result = await ask("login", [value("username"), value("password")], "Signing in...");
  if (result === "totp") {
    show("totp");
    statusLine.textContent = "Enter the code from your authenticator app.";
  } else if (result) {
    statusLine.textContent = "Signed in.";
  }
});

forms.totp.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (await ask("totp", [value("code")], "Checking the code...")) statusLine.textContent = "Signed in.";
});

document.getElementById("forgot").addEventListener("click", () => {
  show("recover");
  statusLine.textContent = "A recovery code sets a new password and removes the authenticator app.";
});

forms.recover.addEventListener("submit", async (event) => {
  event.preventDefault();
  const fields = [value("recover-name"), value("recover-code"), value("recover-password")];
  if (await ask("recover", fields, "Recovering...")) statusLine.textContent = "Signed in.";
});
