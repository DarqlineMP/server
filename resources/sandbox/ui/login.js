// The login form of a connection waiting in PreAuth: the password goes to the auth site over HTTPS, never to the game
// server; what comes back is a signed token the page hands to the game through `darqlinemp.submitAuth`.
const form = document.getElementById("login");
const submit = document.getElementById("submit");
const status = document.getElementById("status");
let grant = null;

darqlinemp.on("login", (login) => {
  grant = login;
  submit.disabled = false;
  status.textContent = login.message || "The first login of a name registers it.";
});

form.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (!grant) return;
  submit.disabled = true;
  status.textContent = "Signing in...";
  try {
    const response = await fetch(`${grant.site}/login`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        username: document.getElementById("username").value,
        password: document.getElementById("password").value,
        ticket: grant.ticket,
      }),
    });
    const answer = await response.json();
    if (!response.ok || !answer.token) {
      status.textContent = answer.error || `The site answered ${response.status}.`;
      submit.disabled = false;
      return;
    }
    status.textContent = "Checking with the game server...";
    darqlinemp.submitAuth(answer.token);
  } catch (e) {
    console.error(`login request failed: ${e}`);
    status.textContent = "The auth site does not answer.";
    submit.disabled = false;
  }
});
