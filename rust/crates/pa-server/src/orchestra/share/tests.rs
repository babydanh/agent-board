use std::time::Duration;

use pa_orchestra::contract::share::ShareState;

use super::links::{Links, Refused, Server};

fn server() -> Server {
    Server {
        port: 1,
        task: tokio::spawn(std::future::pending()),
    }
}

fn add(links: &Links, conductor: &str, lasts: Duration) -> Result<(), String> {
    let listen = || Ok(server());
    let expire = |_| tokio::spawn(std::future::pending::<()>()).abort_handle();
    links.add(conductor, lasts, listen, expire)
}

fn token(links: &Links, conductor: &str) -> String {
    let url = links.state_of(conductor).url.unwrap_or_default();
    url.split_once("token=")
        .map_or_else(String::new, |(_, t)| t.to_owned())
}

#[tokio::test]
async fn a_link_past_its_time_lets_nobody_in() {
    let links = Links::default();
    assert_eq!(add(&links, "o1", Duration::ZERO), Ok(()));
    let refused = links.enter(&token(&links, "o1")).err();
    assert_eq!(refused, Some(Refused::Unknown));
}

#[tokio::test]
async fn a_new_link_replaces_the_old_one_and_twenty_is_the_most() {
    let links = Links::default();
    let minute = Duration::from_mins(1);
    assert_eq!(add(&links, "o1", minute), Ok(()));
    let old = token(&links, "o1");
    assert_eq!(add(&links, "o1", minute), Ok(()));
    assert_eq!(links.enter(&old).err(), Some(Refused::Unknown));
    for n in 2..=20 {
        assert_eq!(add(&links, &format!("o{n}"), minute), Ok(()), "{n}");
    }
    assert!(add(&links, "o21", minute).is_err());
    links.close().await;
    assert_eq!(links.state_of("o1").state, ShareState::Off);
    assert!(
        add(&links, "o1", minute).is_err(),
        "nothing opens after the end"
    );
}
