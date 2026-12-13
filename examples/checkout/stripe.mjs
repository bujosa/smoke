// Stripe Checkout sandbox. Only a trusted server holds the test credential.
import { createHash } from "node:crypto";

const base = "https://api.stripe.com/v1/checkout/sessions";
const cents = 2500;
const sessionId = /^cs_test_[a-zA-Z0-9]+$/;
const reference = key => createHash("sha256").update(key).digest("hex");
const failure = () => new Error("No se pudo validar la sesión de prueba de Stripe.");

async function call(path, form, requestId) {
  const token = process.env.STRIPE_SECRET_KEY;
  if (!token?.startsWith("sk_test_")) throw Error("Configura una clave de prueba de Stripe en el servidor.");
  const headers = { Authorization: "Bearer " + token };
  if (requestId) headers["Idempotency-Key"] = requestId;
  try {
    const reply = await fetch(base + path, {method:form ? "POST" : "GET", headers, body:form,
      redirect:"error", signal:AbortSignal.timeout(8000)});
    if (!reply.ok) throw failure();
    return await reply.json();
  } catch { throw failure(); }
}

function matches(session, ref) {
  return session?.object === "checkout.session" && session.mode === "payment" &&
    session.livemode === false && session.client_reference_id === ref &&
    session.currency === "usd" && session.amount_total === cents;
}

export async function crear_checkout(clave) {
  const ref = reference(clave);
  const origin = process.env.ORKALIO_CHECKOUT_ORIGIN;
  let url;
  try { url = new URL(origin); } catch {}
  if (!url || url.protocol !== "https:" || url.origin !== origin) {
    throw Error("Configura ORKALIO_CHECKOUT_ORIGIN con el origen HTTPS de tu web de prueba.");
  }
  const form = new URLSearchParams({
    mode:"payment", client_reference_id:ref, success_url:origin+"/gracias", cancel_url:origin+"/cancelado",
    "line_items[0][quantity]":"1", "line_items[0][price_data][currency]":"usd",
    "line_items[0][price_data][unit_amount]":String(cents),
    "line_items[0][price_data][product_data][name]":"Entrada de prueba"
  });
  const session = await call("",form,"orkalio-checkout-"+ref);
  if (!matches(session,ref) || !sessionId.test(session.id) || session.status !== "open" ||
      typeof session.url !== "string" || !session.url.startsWith("https://checkout.stripe.com/")) throw failure();
  return {referencia:session.id, enlace:session.url};
}

export async function consultar_checkout(clave, referencia) {
  if (!sessionId.test(referencia)) throw failure();
  const session = await call("/"+referencia);
  if (!matches(session,reference(clave)) || session.id !== referencia) throw failure();
  return session.status === "complete" && session.payment_status === "paid";
}
