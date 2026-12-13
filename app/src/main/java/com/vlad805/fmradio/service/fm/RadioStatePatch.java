package com.vlad805.fmradio.service.fm;

import androidx.annotation.Nullable;

import java.util.Map;

public final class RadioStatePatch {
    private Integer frequency;
    private String ps;
    private String rt;
    private String pi;
    private String country;
    private Integer pty;
    private String ptyn;
    private String ct;
    private Boolean tp;
    private Boolean ta;
    private String ms;
    private int[] af;
    private Boolean stereo;
    private Integer rmssi;
    private Integer sinr;
    // Null omits RT+, an empty map clears all fields, and empty strings clear individual fields.
    private Map<String, String> rtPlusFields;

    public Integer getFrequency() {
        return frequency;
    }

    public void setFrequency(final Integer frequency) {
        this.frequency = frequency;
    }

    public String getPs() {
        return ps;
    }

    public void setPs(final String ps) {
        this.ps = ps;
    }

    public String getRt() {
        return rt;
    }

    public void setRt(final String rt) {
        this.rt = rt;
    }

    public String getPi() {
        return pi;
    }

    public void setPi(final String pi) {
        this.pi = pi;
    }

    public String getCountry() {
        return country;
    }

    public void setCountry(final String country) {
        this.country = country;
    }

    public Integer getPty() {
        return pty;
    }

    public void setPty(final Integer pty) {
        this.pty = pty;
    }

    @Nullable
    public String getPtyn() {
        return ptyn;
    }

    public void setPtyn(@Nullable final String ptyn) {
        this.ptyn = ptyn;
    }

    @Nullable
    public String getCt() {
        return ct;
    }

    public void setCt(@Nullable final String ct) {
        this.ct = ct;
    }

    @Nullable
    public Boolean getTp() {
        return tp;
    }

    public void setTp(final boolean tp) {
        this.tp = tp;
    }

    @Nullable
    public Boolean getTa() {
        return ta;
    }

    public void setTa(final boolean ta) {
        this.ta = ta;
    }

    @Nullable
    public String getMs() {
        return ms;
    }

    public void setMs(@Nullable final String ms) {
        this.ms = ms;
    }

    public int[] getAf() {
        return af;
    }

    public void setAf(final int[] af) {
        this.af = af;
    }

    public Boolean getStereo() {
        return stereo;
    }

    public void setStereo(final Boolean stereo) {
        this.stereo = stereo;
    }

    public Integer getRmssi() {
        return rmssi;
    }

    public void setRmssi(final Integer rmssi) {
        this.rmssi = rmssi;
    }

    public Integer getSinr() {
        return sinr;
    }

    public void setSinr(final Integer sinr) {
        this.sinr = sinr;
    }

    @Nullable
    public Map<String, String> getRtPlusFields() {
        return rtPlusFields;
    }

    public void setRtPlusFields(final Map<String, String> fields) {
        rtPlusFields = fields;
    }

    public boolean isEmpty() {
        return (
                frequency == null &&
                ps == null &&
                rt == null &&
                pi == null &&
                country == null &&
                pty == null &&
                ptyn == null &&
                ct == null &&
                tp == null &&
                ta == null &&
                ms == null &&
                af == null &&
                stereo == null &&
                rmssi == null &&
                sinr == null &&
                rtPlusFields == null
        );
    }
}
