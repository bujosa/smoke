# {{NAME}}

Abre `src/lib.ae` para editar `slugify` y `clamp`. La biblioteca se crea sin permisos declarados.

```sh
aether verify
aether pkg pack
```

En una aplicación situada junto a esta carpeta, ejecuta `aether add {{NAME}} --path ../{{NAME}}` y añade `import "{{NAME}}"` al archivo de entrada. Revisa los permisos con `aether pkg audit`.
