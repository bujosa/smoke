CREATE TABLE IF NOT EXISTS smoke_trabajos (
  clave text PRIMARY KEY,
  carga text NOT NULL,
  creado timestamptz NOT NULL DEFAULT now(),
  disponible timestamptz NOT NULL DEFAULT now(),
  intento integer NOT NULL DEFAULT 0,
  estado text NOT NULL DEFAULT 'pendiente'
    CHECK (estado IN ('pendiente', 'reservado', 'hecho', 'agotado')),
  reserva uuid
);
CREATE INDEX IF NOT EXISTS smoke_pendientes
  ON smoke_trabajos (creado, clave) WHERE estado IN ('pendiente', 'reservado');
