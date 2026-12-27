//! V1 message composer and message inspector, using disposable loopback brokers.
use super::*;

const TOPIC: &str = "gpui_sample";
const PAYLOAD: &str = r#"{"event":"已发送","id":17}"#;

pub(super) fn run(page: &mut Live<'_>, engine: &str, port: u64, config: &Value) {
    let (title, default_port) = match engine {
        "kafka" => ("Apache Kafka", "9092"),
        "mqtt" => ("MQTT Broker", "1883"),
        "pulsar" => ("Apache Pulsar", "8080"),
        "mq" => ("Message Queue (RabbitMQ / Pulsar)", "15672"),
        "rabbitmq" => ("RabbitMQ", "15672"),
        _ => panic!("unsupported broker"),
    };
    page.wait("engine picker", |all| {
        all.iter()
            .any(|n| n.props["placeholder"] == "Search engines...")
    });
    page.change(
        "Input",
        |n| n.props["placeholder"] == "Search engines...",
        title,
    );
    click(
        page.ui,
        match engine {
            "kafka" => "plugin-button-Apache Kafka",
            "mqtt" => "plugin-button-MQTT Broker",
            "pulsar" => "plugin-button-Apache Pulsar",
            "mq" => "plugin-button-Message Queue (RabbitMQ / Pulsar)",
            _ => "plugin-button-RabbitMQ",
        },
    );
    page.wait("broker loopback", |all| {
        all.iter().any(|n| n.props["value"] == "127.0.0.1")
            && all.iter().any(|n| n.props["value"] == default_port)
    });
    page.change(
        "Input",
        |n| n.props["value"] == default_port,
        &port.to_string(),
    );
    let rabbit = engine == "rabbitmq";
    let mqtt = engine == "mqtt";
    if rabbit {
        page.change(
            "Input",
            |n| n.props["placeholder"] == "netcatty",
            config["username"].as_str().unwrap(),
        );
        page.change(
            "Input",
            |n| n.props["type"] == "password",
            config["password"].as_str().unwrap(),
        );
    }
    click(page.ui, "plugin-button-Save & Connect");
    let pulsar = matches!(engine, "pulsar" | "mq");
    let probe = config["pulsarProbe"].as_str();
    assert!(pulsar || probe.is_none());
    page.text(&if pulsar { "pulsar" } else { engine }.to_uppercase());
    if mqtt || rabbit || (pulsar && probe.is_none()) {
        page.text(if mqtt {
            "Subscribe Topic"
        } else if pulsar {
            "New Topic"
        } else {
            "New Queue"
        });
        click(
            page.ui,
            if mqtt {
                "plugin-button-Subscribe Topic"
            } else if pulsar {
                "plugin-button-New Topic"
            } else {
                "plugin-button-New Queue"
            },
        );
        let placeholder = if mqtt {
            "sensors/+/temperature"
        } else {
            "orders.events"
        };
        page.wait("topic input", |all| {
            all.iter().any(|n| n.props["placeholder"] == placeholder)
        });
        page.change("Input", |n| n.props["placeholder"] == placeholder, TOPIC);
        click(
            page.ui,
            if mqtt {
                "plugin-button-Subscribe"
            } else {
                "plugin-button-Create"
            },
        );
        page.text(if mqtt {
            "Subscribed to gpui_sample"
        } else {
            "Created gpui_sample"
        });
        page.text(TOPIC);
    }
    // The Kafka fixture provisions one empty topic. Do not bypass discovery
    // by typing it into the publish form when the driver returns no topics.
    page.text(if rabbit { "Queues (1)" } else { "Topics (1)" });
    if probe.is_none() {
        click(page.ui, "plugin-button-Publish");
        page.text("Publish Message");
        page.wait("selected topic", |all| {
            all.iter()
                .any(|n| n.kind == "Input" && n.props["value"] == TOPIC)
        });
        if mqtt {
            page.change("Select", |n| n.props["value"] == "0", "1");
        }
        page.change(
            "Textarea",
            |n| {
                n.props["value"]
                    .as_str()
                    .is_some_and(|s| s.contains("ping"))
            },
            PAYLOAD,
        );
        if config["pulsarRetry"] == true {
            assert!(pulsar && config["pulsarObserver"] != true);
            for error in ["quota exceeded", "Pulsar did not confirm publication"] {
                click(page.ui, "plugin-button-Publish Message");
                page.wait(
                    "failed publish retains draft and allows manual retry",
                    |all| {
                        assert!(!all
                            .iter()
                            .any(|n| n.text == "Published message to gpui_sample"));
                        all.iter().any(|n| n.text == error)
                            && all
                                .iter()
                                .any(|n| n.kind == "Textarea" && n.props["value"] == PAYLOAD)
                            && all.iter().any(|n| {
                                n.kind == "Button"
                                    && n.props["title"] == "Publish Message"
                                    && n.props["disabled"] != true
                            })
                    },
                );
            }
        }
        click(page.ui, "plugin-button-Publish Message");
        page.text("Published message to gpui_sample");
    }
    let expected = probe.unwrap_or(PAYLOAD);
    click(page.ui, "plugin-button-Messages (0)");
    page.text("Peek / Fetch");
    page.wait("receive from target", |all| {
        all.iter()
            .any(|n| n.kind == "Input" && n.props["value"] == TOPIC)
    });
    page.change("Input", |n| n.props["value"] == "20", "1");
    click(page.ui, "plugin-button-Peek / Fetch");
    page.text("Messages (1)");
    page.text(expected);
    page.wait("received payload in inspector", |all| {
        all.iter().any(|n| {
            n.kind == "Textarea" && n.props["value"] == expected && n.props["readOnly"] == true
        })
    });
    if config["pulsarObserver"] == true {
        assert!(pulsar && probe.is_none());
        let dir = std::path::PathBuf::from(std::env::var_os("NETCATTY_PULSAR_SIGNALS").unwrap());
        std::fs::write(dir.join("received"), []).unwrap();
        page.wait("independent Pulsar read", |_| {
            dir.join("verified").is_file()
        });
    }
    if mqtt || rabbit || pulsar {
        click(
            page.ui,
            if mqtt || pulsar {
                "plugin-button-Topics (1)"
            } else {
                "plugin-button-Queues (1)"
            },
        );
        page.text(if mqtt { "Unsubscribe" } else { "Delete" });
        page.text(TOPIC);
        click(
            page.ui,
            if mqtt {
                "plugin-button-Unsubscribe"
            } else {
                "plugin-button-Delete"
            },
        );
        page.text(if mqtt {
            "Unsubscribed gpui_sample"
        } else {
            "Deleted gpui_sample"
        });
        page.text("No queues or topics found.");
    }
}
