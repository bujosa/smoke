# Registro de bibliotecas con dependencias

Una biblioteca del registro puede usar otras versiones publicadas en el mismo registro. Cada copia publicada guarda la versión exacta y la huella del contenido de sus dependencias. La huella de una biblioteca cubre así todo lo que trae consigo.

## Publica una biblioteca que usa otra

En una carpeta de trabajo nueva ejecuta

```sh
smoke new package base --es
smoke pkg publish base --registry ./registro
smoke new package medio --es
smoke add base --registry ./registro --version 0.1.0 --dir medio
```

Reemplaza el contenido de `medio/src/lib.smoke` por el siguiente código. Así evitas duplicar las funciones de la plantilla que ya vienen de `base`.

```smoke
import "base"

fn enlace(titulo: String) -> String {
  "/articulos/" + slugify(titulo)
}
```

Publica y consume la biblioteca.

```sh
smoke pkg publish medio --registry ./registro
smoke new console saludo --es
smoke add medio --registry ./registro --version 0.1.0 --dir saludo
smoke pkg audit saludo --locked
```

Reemplaza `saludo/app.smoke` por este programa.

```smoke
import "medio"

fn main() {
  print(enlace("Hola Mundo"))
}
```

Desde `saludo` ejecuta `smoke run`. Verás `/articulos/hola-mundo`. Regresa a la carpeta anterior con `cd ..`.

El manifiesto publicado de `medio` contiene la dependencia fijada.

```json
"dependencies": {
  "base": {
    "path": "../../base/0.1.0",
    "version": "0.1.0",
    "integrity": "sha256:…"
  }
}
```

La ruta es relativa al registro. Puedes copiar o mover el registro completo y las versiones siguen verificándose.

## Qué se comprueba

`pkg publish` y `add --registry` revisan la biblioteca y todas sus dependencias antes de escribir.

| Caso | Resultado |
| --- | --- |
| La dependencia se añadió con `--path`, con `--git` o desde otro registro | `pkg publish` la rechaza |
| El contenido de una dependencia no coincide con la huella fijada | `Integrity check failed` |
| Falta una dependencia en el registro | `Missing local package` |
| Una copia publicada no fija versión e integridad | `no pinned registry version and integrity` |
| Dos versiones del mismo paquete en un mismo conjunto | `Conflicting versions` |
| Una dependencia puede usar un permiso que la biblioteca no declara | `must declare permission` |
| Dependencias circulares o más de 64 paquetes | Se rechaza |

Una biblioteca responde por los permisos de sus dependencias. Declara el permiso en la biblioteca o limita la dependencia con `--permissions` al añadirla.

`pkg audit --locked` compara la dependencia directa con `smoke.lock`. Para cada dependencia indirecta compara la versión y la huella con las fijadas por la biblioteca que la usa. Un archivo cambiado en cualquier nivel aparece como infracción.

## Distribución firmada

`scripts/registro.mjs` distribuye el conjunto completo.

```sh
node scripts/registro.mjs firmar registro medio@0.1.0 /ruta/privada.pem catalogo
node scripts/registro.mjs servir catalogo 8787
```

Deja el servidor abierto. En otra terminal de la misma carpeta, instala y audita una copia. Usa la clave pública que hayas obtenido por un canal independiente.

```sh
node scripts/registro.mjs traer http://127.0.0.1:8787 medio@0.1.0 /ruta/publica.pem cache
smoke new console consumidor --es
smoke add medio --version 0.1.0 --registry cache --dir consumidor
smoke pkg audit consumidor --locked
```

- `firmar` firma la versión pedida y las dependencias que falten en el catálogo. Si el catálogo ya tiene una dependencia, debe estar firmada con la misma clave y tener el contenido fijado.
- `traer` descarga la versión y sus dependencias. Verifica cada firma con la clave pública indicada y cada huella con la fijada por la biblioteca firmada. Solo escribe en la caché cuando todo el conjunto es válido. Instala primero las dependencias.
- La instalación es atómica por versión. Si una escritura falla, algunas dependencias ya verificadas podrían quedar instaladas.
- Una dependencia que ya está en la caché no se descarga. Se vuelve a leer y debe coincidir con la huella fijada.

## Servir un registro por HTTP

Un registro es una carpeta. Cualquier servidor de archivos estáticos puede servirla, sin base de datos ni programa propio.

```sh
smoke add medio --registry https://paquetes.example.com --version 0.1.0
```

`smoke.json` guarda la dirección y la versión exacta. No guarda rutas de tu equipo.

```json
"dependencies": {
  "medio": { "registry": "https://paquetes.example.com", "version": "0.1.0" }
}
```

En otro equipo, o en integración continua, ejecuta `smoke install`. Descarga la versión y todas sus dependencias, y las verifica igual que un registro local. Sin ese paso, el compilador responde `Run 'smoke install' first`.

| Situación | Resultado |
| --- | --- |
| La versión ya está en el equipo y no ha cambiado | No se descarga |
| El registro sirve otro contenido para una versión anotada en `smoke.lock` | `changed`, y `smoke.lock` no cambia |
| La copia del equipo fue editada | Se descarga otra vez y se verifica |
| Dos registros tienen un paquete con el mismo nombre | Cada uno conserva el suyo |
| La dirección contiene usuario y contraseña | Se rechaza, porque `smoke.json` la guardaría. Usa `~/.netrc` |

Las copias están en `~/.smoke/registry-cache`. Cambia el lugar con `SMOKE_REGISTRY_CACHE` y usa el mismo valor en todos los comandos del proyecto.

[Smokehouse](../apps/smokehouse/README.md) es la página del registro. Se copia en la misma carpeta y muestra los paquetes, lo que puede hacer cada uno y el comando para añadirlo.

## Límites

- Las dependencias de una biblioteca del registro deben estar en el mismo registro. No se admiten rangos de versiones ni resolución automática. Cada conjunto usa una sola versión por paquete.
- `smoke.lock` sigue en la versión 1 y enumera las dependencias directas. Las indirectas quedan cubiertas por las huellas encadenadas en los manifiestos publicados.
- `add` y `pkg audit --locked` verifican la integridad. Compilar o ejecutar no vuelve a calcular huellas. Ejecuta la auditoría antes de construir.
- La primera vez, la huella de una dependencia directa añadida desde un registro sin firma procede de ese registro, local o remoto. Usa registros de confianza o el flujo firmado.
- Todo el conjunto firmado se verifica con una única clave pública. No hay revocación de claves ni servicio público de registro.
- Cada versión firmada ocupa hasta 4 MiB y 256 archivos. Un conjunto alcanza 64 paquetes como máximo.
