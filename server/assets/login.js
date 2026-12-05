"use strict";

document.getElementById("login").addEventListener("submit", function () {
  const password = document.getElementById("password");
  document.getElementById("digest").value = sha3_512(password.value);
  password.value = "";
});
