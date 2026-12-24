// The folder this page is in, which is the address of the registry.
export function registry_address() {
  return new URL(".", document.baseURI).href.replace(/\/$/, "");
}
