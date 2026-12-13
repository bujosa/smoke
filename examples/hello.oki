service Saludos {
  @get "/hello"
  fn saludar() -> String {
    "Hello, world!"
  }
}

test "devuelve el saludo" {
  assert Saludos.saludar() == "Hello, world!"
}
