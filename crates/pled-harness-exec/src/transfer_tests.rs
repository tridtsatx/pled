use super::parse_transfer_percent as pct;

#[test]
fn rsync_overall_and_per_file() {
    assert_eq!(
        pct("  1,234,567,890  45%   12.34MB/s    0:01:23 (xfr#3, to-chk=10/50)"),
        Some(45.0)
    );
    assert_eq!(pct("      1.23G  45%   12.34MB/s    0:01:23"), Some(45.0));
    assert_eq!(
        pct("         32,768 100%    1.20MB/s    0:00:00"),
        Some(100.0)
    );
    assert_eq!(pct("  5.4G   7%  98.1kB/s   12:01:23"), Some(7.0));
}

#[test]
fn curl_meter_download_and_upload() {
    let download = " 45 35.0G   45 15.7G    0     0  42.1M      0  0:14:12  0:06:23  0:07:49 41.9M";
    assert_eq!(pct(download), Some(45.0));
    let upload = " 30  100M    0     0   30  30.0M      0  9.0M  0:00:11  0:00:03  0:00:08 9.1M";
    assert_eq!(pct(upload), Some(30.0));
    let done = "100 1234  100  1234    0     0   5000      0 --:--:-- --:--:-- --:--:--  5010";
    assert_eq!(pct(done), Some(100.0));
}

#[test]
fn curl_meter_header_is_not_progress() {
    assert_eq!(
        pct("  % Total    % Received % Xferd  Average Speed   Time    Time     Time  Current"),
        None
    );
    assert_eq!(
        pct("                                 Dload  Upload   Total   Spent    Left  Speed"),
        None
    );
}

#[test]
fn wget_bar_and_dots() {
    assert_eq!(
        pct("45%[=====>           ] 12.3M  1.2MB/s    eta 3s"),
        Some(45.0)
    );
    assert_eq!(
        pct("100%[===================>] 35.0G  80.1MB/s   in 7m"),
        Some(100.0)
    );
    assert_eq!(
        pct("  10240K .......... .......... .......... ..........  45% 1.20M 3s"),
        Some(45.0)
    );
}

#[test]
fn pv_with_and_without_eta() {
    assert_eq!(
        pct("1.20GiB 0:00:10 [ 120MiB/s] [=====>      ] 45% ETA 0:00:12"),
        Some(45.0)
    );
    assert_eq!(pct("[=====>       ] 45%"), Some(45.0));
}

#[test]
fn plain_text_is_not_a_transfer() {
    for line in [
        "Compiling foo v0.1.0",
        "downloaded 45% of the budget, 12 MB/s was the goal",
        "12 34 56",
        "scp: ok",
        "",
    ] {
        assert_eq!(pct(line), None, "{line:?}");
    }
}
