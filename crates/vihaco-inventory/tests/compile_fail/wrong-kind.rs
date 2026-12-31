use vihaco_inventory::{Component, Composite, Inventory};

fn coverage(_: &Inventory<Component>) {}

fn generate(machine: &Inventory<Composite>, unknown: &Inventory) {
    coverage(machine);
    coverage(unknown);
}

fn main() {}
