// Check the browser's submit adapter against Node/OpenSSL's independent SHA3.
// Run with Node >= 18: node tools/check_login_asset.cjs
"use strict";
const assert = require("node:assert/strict");
const crypto = require("node:crypto");

global.sha3_512 = require("../server/assets/sha3.min.js").sha3_512;
let submit;
const fields = {
  login: {
    addEventListener: (name, callback) => {
      assert.equal(name, "submit");
      submit = callback;
    },
  },
  password: { value: "" },
  digest: { value: "" },
};
global.document = { getElementById: (name) => fields[name] };
require("../server/assets/login.js");
for (const password of ["password", "пароль 🦀", "a\0b"]) {
  fields.password.value = password;
  submit();
  assert.equal(fields.digest.value, crypto.createHash("sha3-512").update(password).digest("hex"));
  assert.equal(fields.password.value, "");
}
console.log("Browser form digest adapter: 3 independent SHA3 vectors passed");
