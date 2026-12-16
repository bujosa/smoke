// Onza v1.8 Example — E-Commerce Checkout with impl Domain Methods, Foreign Keys & Transactions

@timestamps
model Product {
  id: String
  @unique sku: String
  title: String
  price_cents: Int
  stock: Int
}

@timestamps
model Order {
  id: String
  @ref(Product, restrict) product_id: String
  qty: Int
  total_cents: Int
  status: String
}

impl Product {
  fn has_stock(self, qty: Int) -> Bool {
    qty > 0 && self.stock >= qty
  }

  fn line_total(self, qty: Int) -> Int {
    self.price_cents * qty
  }
}

fn format_price_usd(cents: Int) -> String {
  let d = floor(cents / 100)
  let r = cents - d * 100
  let pad = if r < 10 { "0{r}" } else { "{r}" }
  "${d}.{pad}"
}

service StoreApi {
  @get "/api/products"
  fn catalog() -> List<Product> uses [db.read] {
    db.all("Product")
  }

  @post "/api/products"
  fn add_product(sku: String, title: String, price_cents: Int, stock: Int) -> Result<Product, String> uses [db.write] {
    let p = Product(
      id: uid(),
      sku: sku.trim().to_upper(),
      title: title.trim(),
      price_cents: price_cents,
      stock: stock
    )
    db.insert("Product", p)
    ok(p)
  }

  @post "/api/orders"
  fn place_order(product_id: String, qty: Int) -> Result<Order, String> uses [db.read, db.write] {
    let product = db.find("Product", product_id).ok_or("Product not found")?
    if !product.has_stock(qty) {
      return err("Insufficient stock for {product.title}")
    }
    let updated = product.with(stock: product.stock - qty)
    db.update("Product", product.id, updated)
    let order = Order(
      id: uid(),
      product_id: product.id,
      qty: qty,
      total_cents: product.line_total(qty),
      status: "confirmed"
    )
    db.insert("Order", order)
    ok(order)
  }
}

test "ecommerce domain methods and price formatting" {
  let p = Product(id: "p1", sku: "OZ-HOODIE", title: "Onza Hoodie", price_cents: 4950, stock: 5)
  assert(p.has_stock(2))
  assert(!p.has_stock(10))
  assert(p.line_total(2) == 9900)
  assert(format_price_usd(p.line_total(2)) == "$99.00")
}
