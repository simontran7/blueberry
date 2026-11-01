#[salsa::db]
#[derive(Default)]
pub struct BlueberryDatabase {
    storage: salsa::Storage<Self>,
}

#[salsa::db]
impl salsa::Database for BlueberryDatabase {}
