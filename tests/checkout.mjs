import { compilerPath, root } from "../scripts/local-compiler.mjs";
import test from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { withLocalServer } from "../scripts/check-hello.mjs";

const bin = compilerPath();

// Run inside the generated server. No provider sockets or inherited credentials.
function offline() {
  let session, reads = 0;
  globalThis.fetch = async (url, init) => {
    const endpoint = "https://api.stripe.com/v1/checkout/sessions";
    if (init.redirect !== "error" || init.headers.Authorization !== "Bearer " + process.env.STRIPE_SECRET_KEY) throw Error();
    if (url === endpoint && init.method === "POST") {
      const ref = init.body.get("client_reference_id");
      if (!/^[a-f0-9]{64}$/.test(ref) || init.headers["Idempotency-Key"] !== "orkalio-checkout-" + ref ||
          init.body.get("line_items[0][price_data][unit_amount]") !== "2500" ||
          init.body.get("success_url") !== "https://app.example/gracias" || session) throw Error();
      session = {id:"cs_test_123", object:"checkout.session", status:"open", payment_status:"unpaid",
        mode:"payment", client_reference_id:ref, livemode:false, currency:"usd", amount_total:2500,
        url:"https://checkout.stripe.com/demo"};
      return Response.json(session);
    }
    if (!session || url !== endpoint + "/" + session.id || init.method !== "GET") throw Error();
    const paid = {...session, status:"complete", payment_status:"paid"};
    const answers = [session, {...paid, amount_total:1}, {...paid, client_reference_id:"otro"},
      {...paid, livemode:true}, {...paid, currency:"eur"}, {...paid, id:"cs_test_999"}, paid];
    if (reads >= answers.length) throw Error();
    return Response.json(answers[reads++]);
  };
}

test("Checkout devuelve el mismo pedido y confirma solo con datos válidos del proveedor", async t => {
  const cwd = mkdtempSync(join(tmpdir(), "orkalio-checkout-"));
  t.after(() => rmSync(cwd, {recursive:true,force:true}));
  execFileSync(bin, ["build", join(root,"examples/checkout/app.oki"),"--target","server","--out",cwd,"--strict","--minify"]);
  writeFileSync(join(cwd,"mock.mjs"), "(" + offline.toString() + ")();");
  const options = {NODE_OPTIONS:"--import=./mock.mjs", ORKALIO_CHECKOUT_ORIGIN:"https://app.example"};
  const post = (request, path, token) => request("/api/" + path, {
    method:"POST", headers: token ? {Authorization:"Bearer " + token} : {},
  });
  const visit = async request => {
    const visitor = await post(request, "visitas");
    assert.equal(visitor.status, 200);
    const token = await visitor.json();
    assert.ok(typeof token === "string" && token.length > 20);
    return token;
  };
  const order = "pagos/unico", confirm = order + "/confirmar";
  await withLocalServer(cwd, async request => {
    const result = await post(request,order,await visit(request));
    assert.equal(result.status,400);
    assert.match((await result.json()).error,/clave de prueba/);
  },process.execPath,options);
  await withLocalServer(cwd, async request => {
    assert.equal((await post(request,order)).status,401);
    const ana = await visit(request), bea = await visit(request);
    const create = async () => {
      const result = await post(request,order,ana);
      assert.equal(result.status,200);
      assert.deepEqual(await result.json(),{referencia:"cs_test_123", enlace:"https://checkout.stripe.com/demo"});
    };
    await create();
    await create();
    assert.equal((await post(request,confirm,bea)).status,404);
    assert.equal(await (await post(request,confirm,ana)).json(),false);
    for(let i = 0; i < 5; i++) {
      const bad = await post(request,confirm,ana);
      assert.equal(bad.status,400);
      assert.match((await bad.json()).error,/validar la sesión/);
    }
    // The final retry must be served locally. The fake provider rejects extra calls.
    for(let i = 0; i < 2; i++) assert.equal(await (await post(request,confirm,ana)).json(),true);
    assert.equal((await post(request,confirm,bea)).status,404);
  },process.execPath,{...options,STRIPE_SECRET_KEY:"sk_test_" + randomUUID()});
});
