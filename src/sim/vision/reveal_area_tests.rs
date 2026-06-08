use super::*;
use crate::sim::intern::StringInterner;
use serde_json::Value;

const GRID: (u16, u16) = (128, 128);

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn cells(text: &Value) -> Vec<(u16, u16)> {
    text.as_str()
        .unwrap()
        .split_whitespace()
        .map(|pair| {
            let (x, y) = pair.split_once(',').unwrap();
            (x.parse().unwrap(), y.parse().unwrap())
        })
        .collect()
}

fn height_grid(levels: &Value) -> Vec<u8> {
    let width = usize::from(GRID.0);
    let mut grid = vec![0; width * usize::from(GRID.1)];
    for item in levels.as_str().unwrap().split_whitespace() {
        let (cell, level) = item.split_once('=').unwrap();
        let (x, y) = cell.split_once(',').unwrap();
        let (x, y): (usize, usize) = (x.parse().unwrap(), y.parse().unwrap());
        grid[y * width + x] = level.parse::<i8>().unwrap() as u8;
    }
    grid
}
