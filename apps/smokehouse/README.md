# Smokehouse

The page of a Smoke package registry, written in Smoke. It lists the packages, says in words what each one can do and gives the command to install it.

A registry is a folder. `smoke pkg publish` fills it, and any server of static files can host it, so there is no service to run and no database.

```sh
# 1. Put packages in a folder
smoke pkg publish packages/smoke-money --registry ./registry

# 2. Put this page next to them
smoke build apps/smokehouse/app.smoke --target web --out house
cp -R house/web/. registry/

# 3. Serve the folder
python3 -m http.server 8080 -d registry
```

Open `http://localhost:8080`, or use the registry without the page:

```sh
smoke pkg search money --registry http://localhost:8080
smoke add smoke-money --registry http://localhost:8080 --version 1.0.0
```

The page reads `index.json`, which every publication updates. Publish more packages without building the page again.

## Who can publish

Whoever can write to the folder. The page only reads, and has no accounts. For packages of a company, protect the server and keep the user and password in `~/.netrc`, never in the address.

## What a project keeps

`smoke.json` holds the address and the exact version. `smoke.lock` holds the digest of the content. On another computer, `smoke install` downloads the same versions with their dependencies and refuses a version whose content changed. [How it works](../../docs/REGISTRO.md#servir-un-registro-por-http).
