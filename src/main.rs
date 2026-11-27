use std::error::Error;
use std::net::SocketAddr;

use bluest::Adapter;
use futures_lite::stream::StreamExt;
use serde::Serialize;
use tokio::sync::watch::{self, Receiver, Sender};
use warp::Filter;

#[tokio::main]
async fn main() {
    let (tx, rx) = watch::channel(HeartRate {
        value: 0,
        sensor_contact: None,
    });
    let result = tokio::join!(ble_scanner(tx), web_server(rx));
    println!("{result:?}");
}

#[derive(Serialize)]
struct HeartRate {
    value: u16,
    sensor_contact: Option<bool>,
}

async fn web_server(rx: Receiver<HeartRate>) -> Result<(), Box<dyn Error>> {
    // 从 exe 同目录读取 index.html，而不是内嵌
    let root = warp::path::end().map(|| {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let html_path = exe_dir.join("index.html");
        let html = std::fs::read_to_string(&html_path)
            .unwrap_or_else(|_| format!("<h1>Error: index.html not found at {:?}</h1>", html_path));
        warp::reply::html(html)
    });

    let heartrate = warp::path!("heartrate").then(move || {
        let mut rx = rx.clone();
        async move {
            drop(rx.borrow_and_update());
            rx.changed().await.unwrap();
            warp::reply::json(&rx.borrow().value)
        }
    });

    let socket_addr: SocketAddr = ([127, 0, 0, 1], 3030).into();
    println!("Start listening at http://{socket_addr:?}");

    warp::serve(warp::get().and(root).or(heartrate))
        .run(socket_addr)
        .await;
    Err("Server stopped".into())
}

async fn ble_scanner(tx: Sender<HeartRate>) -> Result<(), Box<dyn Error>> {
    let adapter = Adapter::default()
        .await
        .ok_or("Bluetooth adapter not found")?;
    adapter.wait_available().await?;

    println!("Starting scan");
    // 扫描所有广播设备，不按服务 UUID 过滤
    let mut scan = adapter.scan(&[]).await?;
    println!("Scan started");

    while let Some(discovered_device) = scan.next().await {
        if let Some(manufacturer_data) = discovered_device.adv_data.manufacturer_data {
            // 小米厂商 ID
            if manufacturer_data.company_id != 0x0157 {
                continue;
            }
            // 心率在广播数据的第 4 个字节
            if manufacturer_data.data.len() > 3 {
                let heart_rate = manufacturer_data.data[3] as u16;
                let name = discovered_device.device.name().unwrap_or_default();
                let rssi = discovered_device.rssi.unwrap_or_default();
                println!("{name} ({rssi}dBm) Heart Rate: {heart_rate:?}");
                let _ = tx.send(HeartRate {
                    value: heart_rate,
                    sensor_contact: None,
                });
            }
        }
    }
    Err("Scan stopped".into())
}
