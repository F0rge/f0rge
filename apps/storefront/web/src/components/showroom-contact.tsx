import { ArrowUpRight } from "lucide-react";
import { PublicEmailLink } from "@/components/public-email-link";
import { SHOWROOM } from "@/lib/showroom";
import { ReedWake } from "./reed-wake";
import styles from "./showroom-contact.module.css";

export function ShowroomContact() {
  const [street, locality] = SHOWROOM.addressLines;
  const directions = `https://www.google.com/maps/dir/?api=1&destination=${encodeURIComponent(SHOWROOM.address)}`;

  return <section id="visit" aria-labelledby="visit-title" className={styles.frame}>
    <div className={styles.card} data-glass-dark>
      <div className={styles.stage} aria-hidden="true"><ReedWake className={styles.mark} /></div>
      <div className={styles.copy}>
        <h2 id="visit-title" className="sr-only">Visit the showroom</h2>
        <div className={styles.details}>
          <div>
            <h3>Find us</h3>
            <address><span>{street}</span>{" "}<span>{locality}</span></address>
            <p className={styles.note}>{SHOWROOM.note}</p>
            <a className={styles.directions} href={directions}>Get directions <ArrowUpRight size={16} aria-hidden="true" /></a>
          </div>
          <div className={styles.hours}>
            <h3>Opening hours</h3>
            <table aria-label="Showroom opening hours"><tbody>
              {SHOWROOM.hours.map(({ days, short, time }) => <tr key={days}>
                <th scope="row" aria-label={days}>{short}</th>
                <td>{time}</td>
              </tr>)}
            </tbody></table>
          </div>
        </div>
        <div className={styles.contact}>
          {SHOWROOM.phones.map(({ label, number }) => {
            const dial = number.replace(/[^+\d]/g, "").replace(/^0/, "+27");
            return <a key={number} href={`tel:${dial}`}><span>{label}</span>{" "}<span>{number}</span></a>;
          })}
          <div className={styles.email}><span>Email</span><PublicEmailLink address={SHOWROOM.email} /></div>
        </div>
      </div>
    </div>
  </section>;
}
