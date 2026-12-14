interface Props {
  icon: string;
  name: string;
  big?: boolean;
}

export default function InstIcon({ icon, name, big }: Props) {
  const cls = big ? "inst-icon big" : "inst-icon";
  if (icon) return <img className={cls} src={icon} alt="" />;
  return <div className={`${cls} ph`}>{name.slice(0, 1).toUpperCase()}</div>;
}
